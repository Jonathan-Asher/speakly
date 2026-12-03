//! Single settings store: one JSON file in the app config dir, typed structs,
//! seeded defaults on first run. Never contains secrets (keys go to Keychain
//! when translation lands).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use speakly_engine_types::{DictationMode, Profile, TranslateConfig, TranslationProvider};
use tauri::{AppHandle, Manager};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub path: String,
    /// Enable the encoder-context speedup for this model (validated per model).
    pub scale_audio_ctx: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistorySettings {
    pub enabled: bool,
    /// Dictation snippets are the most privacy-sensitive kind; separately
    /// toggleable from history as a whole.
    pub save_dictation: bool,
    /// Days to keep transcripts; `None` = forever.
    #[serde(default)]
    pub retention_days: Option<u32>,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            save_dictation: true,
            retention_days: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// One entry in the microphone priority order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MicChoice {
    /// cpal's device id — stable across reboots and reconnections, unlike the
    /// display name, so this is what selection matches on.
    pub id: String,
    /// Last known display name. Kept only so an entry stays recognisable in
    /// the list while its device is unplugged and cannot be asked its name.
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralSettings {
    #[serde(default = "d_true")]
    pub launch_at_login: bool,
    #[serde(default = "d_true")]
    pub show_dock_icon: bool,
    /// Microphones to record from, best first. The first connected one wins,
    /// so a headset that drops off Bluetooth falls through to the next entry.
    /// Empty = whatever the OS calls the default.
    #[serde(default)]
    pub mic_priority: Vec<MicChoice>,
    /// Recorded from instead while Right ⌘ is held with a dictation hotkey —
    /// an iPhone, say, for better sound away from the desk. `None` turns the
    /// key into nothing.
    #[serde(default)]
    pub second_mic: Option<MicChoice>,
    /// Superseded by `mic_priority`. Still read so an existing single choice
    /// survives the upgrade; never written back, so it fades from the file.
    #[serde(default, skip_serializing)]
    pub mic_device: Option<String>,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub sound_feedback: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            launch_at_login: true,
            show_dock_icon: true,
            mic_priority: Vec::new(),
            second_mic: None,
            mic_device: None,
            theme: Theme::System,
            sound_feedback: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OnboardingSettings {
    #[serde(default)]
    pub completed: bool,
}

fn d_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatesSettings {
    pub auto_check: bool,
    /// Install a found update without being asked, and relaunch into it once
    /// no dictation is running. Off means the Settings screen offers a button
    /// instead — which is only seen by someone who goes looking for it.
    #[serde(default = "d_true")]
    pub auto_install: bool,
}

impl Default for UpdatesSettings {
    fn default() -> Self {
        Self {
            auto_check: true,
            auto_install: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    pub models: HashMap<String, ModelEntry>,
    /// Model loaded into the warm pool at app start.
    pub preload_model_id: Option<String>,
    #[serde(default)]
    pub history: HistorySettings,
    #[serde(default)]
    pub general: GeneralSettings,
    #[serde(default)]
    pub onboarding: OnboardingSettings,
    #[serde(default)]
    pub updates: UpdatesSettings,
}

pub struct SettingsState(pub Mutex<Settings>);

impl Settings {
    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }
}

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .expect("app config dir")
        .join("settings.json")
}

pub fn load_or_seed(app: &AppHandle) -> Settings {
    let path = settings_path(app);
    if let Ok(bytes) = std::fs::read(&path) {
        match serde_json::from_slice::<Settings>(&bytes) {
            Ok(mut s) => {
                if migrate(&mut s) {
                    save(app, &s);
                }
                return s;
            }
            Err(e) => tracing::warn!("settings unreadable ({e}), reseeding"),
        }
    }
    let seeded = seed();
    save(app, &seeded);
    seeded
}

/// Settings written by an older build get new seeded content appended.
/// Returns true when anything changed.
fn migrate(s: &mut Settings) -> bool {
    let has_translate_profile = s
        .profiles
        .iter()
        .any(|p| p.id == "he-en" || p.translate.as_ref().is_some_and(|t| t.enabled));
    let mut changed = false;
    if !has_translate_profile {
        s.profiles.push(he_en_profile());
        changed = true;
    }
    // The single `mic_device` choice became the head of a priority list.
    if let Some(id) = s.general.mic_device.take() {
        if s.general.mic_priority.is_empty() {
            let name = speakly_engine::audio::capture::input_devices()
                .into_iter()
                .find(|d| d.id == id)
                .map(|d| d.name)
                .unwrap_or_else(|| id.clone());
            s.general.mic_priority.push(MicChoice { id, name });
        }
        changed = true;
    }
    changed
}

pub fn save(app: &AppHandle, settings: &Settings) {
    let path = settings_path(app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_vec_pretty(settings) {
        Ok(bytes) => {
            if let Err(e) = std::fs::write(&path, bytes) {
                tracing::warn!("settings save failed: {e}");
            }
        }
        Err(e) => tracing::warn!("settings serialize failed: {e}"),
    }
}

/// First-run defaults: Hebrew and English hold-to-talk profiles. Model paths
/// point at known local files when present; the in-app model manager (P1
/// follow-up) replaces this with managed downloads into the app data dir.
fn seed() -> Settings {
    // Managed (model-manager) locations first, then dev-machine fallbacks.
    let he_candidates = [
        format!(
            "{}/Library/Application Support/com.speakly.app/models/ggml-he-turbo.bin",
            home()
        ),
        format!(
            "{}/Documents/Work/speakly/models-dev/ggml-ivrit-large-v3-turbo.bin",
            home()
        ),
    ];
    let en_candidates = [format!(
        "{}/Library/Application Support/com.speakly.app/models/ggml-turbo.bin",
        home()
    )];

    let mut models = HashMap::new();
    models.insert(
        "he-turbo".to_string(),
        ModelEntry {
            path: first_existing(&he_candidates),
            // Off until validated on real-microphone Hebrew (plan: per-model flag).
            scale_audio_ctx: false,
        },
    );
    models.insert(
        "turbo".to_string(),
        ModelEntry {
            path: first_existing(&en_candidates),
            scale_audio_ctx: true,
        },
    );

    Settings {
        profiles: vec![
            Profile {
                id: "he".into(),
                name: "Hebrew".into(),
                hotkey: "Alt+Space".into(),
                mode: DictationMode::Hold,
                language: "he".into(),
                model_id: "he-turbo".into(),
                translate: None,
                auto_paste: true,
                restore_clipboard: true,
            },
            Profile {
                id: "en".into(),
                name: "English".into(),
                hotkey: "Shift+Alt+Space".into(),
                mode: DictationMode::Hold,
                language: "en".into(),
                model_id: "turbo".into(),
                translate: None,
                auto_paste: true,
                restore_clipboard: true,
            },
            he_en_profile(),
        ],
        models,
        preload_model_id: Some("he-turbo".into()),
        history: HistorySettings::default(),
        general: GeneralSettings::default(),
        onboarding: OnboardingSettings::default(),
        updates: UpdatesSettings::default(),
    }
}

/// Apply side effects of the general settings: Dock icon presence and
/// launch-at-login registration. Called at startup and on every change.
/// The priority order as plain device ids, which is all the engine needs.
pub fn mic_ids(general: &GeneralSettings) -> Vec<String> {
    general.mic_priority.iter().map(|m| m.id.clone()).collect()
}

pub fn apply_general(app: &AppHandle, general: &GeneralSettings) {
    {
        let policy = if general.show_dock_icon {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        };
        if let Err(e) = app.set_activation_policy(policy) {
            tracing::warn!("activation policy: {e}");
        }
    }
    {
        use tauri_plugin_autostart::ManagerExt;
        let autolaunch = app.autolaunch();
        let result = if general.launch_at_login {
            autolaunch.enable()
        } else {
            autolaunch.disable()
        };
        if let Err(e) = result {
            tracing::warn!("autostart: {e}");
        }
    }
}

/// The signature Speakly flow: dictate Hebrew, English lands at the cursor.
fn he_en_profile() -> Profile {
    Profile {
        id: "he-en".into(),
        name: "Hebrew → English".into(),
        hotkey: "Ctrl+Alt+Space".into(),
        mode: DictationMode::Hold,
        language: "he".into(),
        model_id: "he-turbo".into(),
        translate: Some(TranslateConfig {
            enabled: true,
            refine: true,
            provider: TranslationProvider::Groq,
            target_language: "English".into(),
            system_prompt: None,
            instructions: None,
            model: None,
            endpoint: None,
        }),
        auto_paste: true,
        restore_clipboard: true,
    }
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

fn first_existing(candidates: &[String]) -> String {
    candidates
        .iter()
        .find(|p| std::path::Path::new(p).is_file())
        .cloned()
        .unwrap_or_default()
}
