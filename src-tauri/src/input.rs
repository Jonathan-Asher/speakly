//! Central dictation-input dispatcher. Every key source (global-shortcut
//! plugin, bare-modifier event tap) reports here; this module owns the
//! session-level interaction rules:
//!
//! - start on key-down for both modes (zero latency);
//! - a growing combination RETARGETS the running session (⌥ held → +Space =
//!   ⌥Space: same recording, now the ⌥Space profile — the final combination
//!   wins);
//! - a shrinking combination stops a hold session, with a short deferral so a
//!   grow racing its release event can't cause a spurious stop-and-paste;
//! - toggle stops on a clean second tap;
//! - Esc cancels the session;
//! - Right ⌘ held with the hotkey, or pressed during the session, moves it to
//!   the second microphone.
//!
//! Nothing here ever calls back into the global-shortcut plugin from inside
//! its own handler — (un)registering Esc is deferred to the main thread from a
//! detached thread (re-entering the plugin deadlocks it).

use std::sync::atomic::{AtomicBool, Ordering};

/// While the profile editor's hotkey recorder is capturing, dictation keys
/// must reach the webview instead of starting recordings.
static CAPTURE_MODE: AtomicBool = AtomicBool::new(false);

/// Right ⌘ is down, as of the last modifier change the event tap saw. The
/// press that starts a dictation and the key that picks its microphone arrive
/// separately and in either order, so the key's state is kept for the start
/// to read.
static SECOND_MIC_KEY: AtomicBool = AtomicBool::new(false);
use std::sync::{Arc, Mutex};
use std::time::Duration;

use speakly_engine::Engine;
use speakly_engine_types::DictationMode;
use tauri::{AppHandle, Manager};

/// Grace before a hold-release actually stops: a combination change delivers
/// Released(old) and Pressed(new) in unspecified order.
const STOP_DEFER: Duration = Duration::from_millis(60);

#[derive(Default)]
pub struct InputState {
    /// Cancel token of the pending deferred hold-stop, if any.
    deferred_stop: Mutex<Option<Arc<AtomicBool>>>,
}

fn engine(app: &AppHandle) -> Arc<Engine> {
    Arc::clone(&*app.state::<Arc<Engine>>())
}

fn cancel_deferred_stop(app: &AppHandle) {
    if let Some(token) = app
        .state::<InputState>()
        .deferred_stop
        .lock()
        .unwrap()
        .take()
    {
        token.store(true, Ordering::Relaxed);
    }
}

fn schedule_stop(app: &AppHandle) {
    let token = Arc::new(AtomicBool::new(false));
    *app.state::<InputState>().deferred_stop.lock().unwrap() = Some(Arc::clone(&token));
    let engine = engine(app);
    std::thread::spawn(move || {
        std::thread::sleep(STOP_DEFER);
        if !token.load(Ordering::Relaxed) {
            engine.dictation.stop();
        }
    });
}

/// Begin a dictation without blocking the caller.
///
/// Opening a microphone blocks until the device is ready — seconds, for an
/// iPhone reached over Continuity. Callers here are event-tap callbacks, and
/// macOS disables a tap whose callback stops responding: the key release is
/// then never delivered, the recording runs on, and the next press looks like
/// it toggled it off. So the open always happens on its own thread.
fn start_async(app: &AppHandle, profile_id: &str) {
    let app = app.clone();
    let profile_id = profile_id.to_string();
    // Read at the press: by the time the usual microphone is open, the key
    // may be up again.
    let second_at_press = SECOND_MIC_KEY.load(Ordering::Relaxed);
    std::thread::Builder::new()
        .name("speakly-start".into())
        .spawn(move || {
            let engine = engine(&app);
            crate::shortcuts::start_profile(&app, &engine, &profile_id);
            // Right ⌘ was down with the hotkey. This runs once the usual
            // microphone is recording, so the second one opens alongside it.
            // Checked again here too: pressed together with the hotkey, Right
            // ⌘ can land between this thread being spawned and the dictation
            // counting as started, where `second_mic_key_pressed` misses it.
            if second_at_press || SECOND_MIC_KEY.load(Ordering::Relaxed) {
                use_second_mic(&app, &engine);
            }
        })
        .expect("spawn dictation start");
}

/// Record whether Right ⌘ is down. The event tap reports it from every
/// modifier change, each of which carries the whole modifier state, so a key
/// release missed while the tap was briefly off cannot leave it stuck down.
pub fn note_second_mic_key(down: bool) {
    SECOND_MIC_KEY.store(down, Ordering::Relaxed);
}

/// Right ⌘ went down: a dictation already running, or starting, moves to the
/// second microphone.
pub fn second_mic_key_pressed(app: &AppHandle) {
    if CAPTURE_MODE.load(Ordering::Relaxed) {
        return;
    }
    let engine = engine(app);
    if engine.dictation.is_active() {
        use_second_mic(app, &engine);
    }
}

/// Move the running (or starting) dictation to the second microphone, when
/// one is set. Never blocks: the open happens on the engine's own thread.
fn use_second_mic(app: &AppHandle, engine: &Engine) {
    // Read and released before entering the engine, which emits events whose
    // handlers read settings too.
    let second = {
        let state = app.state::<crate::settings::SettingsState>();
        let settings = state.0.lock().unwrap();
        settings.general.second_mic.as_ref().map(|m| m.id.clone())
    };
    match second {
        Some(id) => engine.dictation.use_second_mic(vec![id]),
        None => tracing::info!("Right ⌘ during a dictation, but no second microphone is set"),
    }
}

/// Mode of a profile, read fresh from settings.
fn mode_of(app: &AppHandle, profile_id: &str) -> DictationMode {
    let state = app.state::<crate::settings::SettingsState>();
    let settings = state.0.lock().unwrap();
    settings
        .profile(profile_id)
        .map(|p| p.mode)
        .unwrap_or(DictationMode::Hold)
}

/// A profile's combination went DOWN (combo Pressed, or bare modifier down).
pub fn pressed(app: &AppHandle, profile_id: &str) {
    if CAPTURE_MODE.load(Ordering::Relaxed) {
        return;
    }
    cancel_deferred_stop(app);
    let engine = engine(app);
    match engine.dictation.active_profile_id() {
        None => start_async(app, profile_id),
        Some(current) if current == profile_id => {
            // Second press of the running profile: toggle stops (on the tap's
            // clean release for bare keys, immediately for combos — the caller
            // decides by routing through `toggle_stop_press`). Hold ignores
            // repeats.
            if mode_of(app, profile_id) == DictationMode::Toggle {
                engine.dictation.stop();
            }
        }
        Some(_) => {
            // The combination evolved into a different profile: retarget the
            // running session — same audio, new language/model/translation.
            crate::shortcuts::retarget_profile(app, &engine, profile_id);
        }
    }
}

/// Like `pressed`, but the toggle-stop must wait for a clean release (bare
/// modifiers: a chord like ⌥C mid-recording must not stop-and-paste). Returns
/// true when the caller should treat this press as a pending stop.
pub fn pressed_defer_toggle_stop(app: &AppHandle, profile_id: &str) -> bool {
    if CAPTURE_MODE.load(Ordering::Relaxed) {
        return false;
    }
    cancel_deferred_stop(app);
    let engine = engine(app);
    match engine.dictation.active_profile_id() {
        None => {
            start_async(app, profile_id);
            false
        }
        Some(current) if current == profile_id => mode_of(app, profile_id) == DictationMode::Toggle,
        Some(_) => {
            crate::shortcuts::retarget_profile(app, &engine, profile_id);
            false
        }
    }
}

/// A profile's combination went UP.
pub fn released(app: &AppHandle, profile_id: &str) {
    if CAPTURE_MODE.load(Ordering::Relaxed) {
        return;
    }
    let engine = engine(app);
    let Some(current) = engine.dictation.active_profile_id() else {
        return;
    };
    if current != profile_id {
        // Session was retargeted elsewhere; the new combination owns the stop.
        return;
    }
    if mode_of(app, profile_id) == DictationMode::Hold {
        schedule_stop(app);
    }
}

/// Confirmed clean release of a pending bare-modifier toggle stop.
pub fn toggle_stop_release(app: &AppHandle) {
    engine(app).dictation.stop();
}

pub fn escape(app: &AppHandle) {
    cancel_deferred_stop(app);
    let engine = engine(app);
    let was_active = engine.dictation.is_active();
    engine.dictation.cancel();
    tracing::info!("escape — cancel (dictation was active: {was_active})");
}

/// Arm/disarm the global Esc-cancel hotkey. Always deferred to the main
/// thread from a detached thread so it can never run inside the plugin's own
/// dispatch (that deadlocks) nor block an engine thread.
pub fn set_escape_armed(app: &AppHandle, armed: bool) {
    if crate::paste::accessibility_trusted() {
        // The event tap already watches for Esc, and does it better: it observes
        // the key instead of claiming it, so the focused app still receives its
        // own Esc.
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            use tauri_plugin_global_shortcut::GlobalShortcutExt;
            let Ok(esc) = "Escape".parse::<tauri_plugin_global_shortcut::Shortcut>() else {
                return;
            };
            let result = if armed {
                handle.global_shortcut().register(esc)
            } else {
                handle.global_shortcut().unregister(esc)
            };
            match result {
                Ok(()) => {
                    tracing::info!("escape hotkey {}", if armed { "armed" } else { "disarmed" })
                }
                Err(e) => tracing::warn!("escape hotkey ({armed}) failed: {e}"),
            }
        });
    });
}

/// Enter/leave hotkey-capture mode (the profile editor's recorder). Plugin
/// shortcuts are unregistered so keystrokes reach the webview; the event tap
/// stays up (listen-only) but the guards above ignore it. Deferred to the
/// main thread, same discipline as Esc arming.
pub fn set_capture_mode(app: &AppHandle, active: bool) {
    CAPTURE_MODE.store(active, Ordering::Relaxed);
    let app = app.clone();
    std::thread::spawn(move || {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            use tauri_plugin_global_shortcut::GlobalShortcutExt;
            if active {
                if let Err(e) = handle.global_shortcut().unregister_all() {
                    tracing::warn!("capture-mode unregister: {e}");
                }
            } else {
                let engine = Arc::clone(&*handle.state::<Arc<Engine>>());
                let settings = handle
                    .state::<crate::settings::SettingsState>()
                    .0
                    .lock()
                    .unwrap()
                    .clone();
                crate::shortcuts::reregister(&handle, engine, &settings);
            }
        });
    });
}
