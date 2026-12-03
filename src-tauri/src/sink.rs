//! The engine→app bridge: receives EngineEvents on engine threads, forwards
//! them to the UI as Tauri events, drives tray/HUD state, and performs the
//! app-side half of dictation (paste) when a transcript is ready.

use serde_json::json;
use speakly_engine::{EngineEvent, EventSink, Phase, SecondMic};
use tauri::{AppHandle, Emitter, Manager};

use crate::paste::{paste_text, PasteOutcome};
use crate::settings::{ModelEntry, SettingsState};
use crate::{hud, tray};

pub struct AppSink {
    pub app: AppHandle,
}

/// Queue UI work on the main thread WITHOUT blocking the caller.
///
/// Engine events are emitted synchronously on whatever thread produced them —
/// including the main thread, when a hotkey handler calls into the engine.
/// Touching tray/window/sound APIs inline from there is re-entrant UI work on
/// a busy main thread, which wedges the app. Everything UI-shaped goes through
/// here instead: `run_on_main_thread` queues onto the event loop, so the work
/// runs after the current handler returns, never inside it.
pub fn on_ui<F>(app: &AppHandle, f: F)
where
    F: FnOnce(AppHandle) + Send + 'static,
{
    let target = app.clone();
    if let Err(e) = app.run_on_main_thread(move || f(target)) {
        tracing::warn!("ui dispatch failed: {e}");
    }
}

/// Return the tray and pill to idle — but only when no dictation is running.
///
/// Terminal signals from a finished session can land after the next one has
/// begun: a finalize thread emitting `Idle`, or an idle timer armed before
/// the new press. Acting on those takes the live session's pill down while it
/// is still recording, which looks like the app has stopped working even
/// though the dictation completes and pastes normally.
///
/// Must be called on the UI thread, where it is ordered against the `show`
/// that a new session queues. Returns false when a dictation is running and
/// the signal was therefore ignored.
fn idle_if_finished(app: &AppHandle) -> bool {
    if app
        .state::<std::sync::Arc<speakly_engine::Engine>>()
        .dictation
        .is_active()
    {
        tracing::info!("ignored a stale idle signal — a dictation is running");
        return false;
    }
    tray::set_state(app, "idle");
    hud::hide(app);
    true
}

impl AppSink {
    fn emit_state(&self, phase: &str, profile_id: &str) {
        crate::input::set_escape_armed(&self.app, phase == "listening");
        hud::note_state(phase, profile_id);
        let phase_owned = phase.to_string();
        on_ui(&self.app, move |app| {
            if phase_owned == "idle" {
                idle_if_finished(&app);
                return;
            }

            tray::set_state(&app, &phase_owned);
            if phase_owned == "listening" {
                hud::show(&app);
                crate::sound::play(&app, crate::sound::Cue::Start);
            }
        });
        let _ = self.app.emit(
            "dictation://state",
            json!({ "phase": phase, "profileId": profile_id }),
        );
    }
}

impl EventSink for AppSink {
    fn emit(&self, event: EngineEvent) {
        match event {
            EngineEvent::DictationState { phase, profile_id } => {
                self.emit_state(phase.as_str(), &profile_id);
                if phase == Phase::Error {
                    schedule_idle(&self.app, profile_id, 4_500);
                } else if phase == Phase::Cancelled {
                    schedule_idle(&self.app, profile_id, 900);
                }
            }
            EngineEvent::Microphone {
                profile_id,
                name,
                second,
            } => {
                // The second microphone's own name, for the pill to show while
                // it is still opening or once it turned out unreachable.
                let wanted = {
                    let state = self.app.state::<SettingsState>();
                    let settings = state.0.lock().unwrap();
                    settings.general.second_mic.as_ref().map(|m| m.name.clone())
                };
                let (state, reason) = match second {
                    None => (None, None),
                    Some(SecondMic::Opening) => (Some("opening"), None),
                    Some(SecondMic::Live) => (Some("live"), None),
                    Some(SecondMic::Failed(reason)) => (Some("failed"), Some(reason)),
                };
                let payload = json!({
                    "profileId": profile_id,
                    "name": name,
                    "second": state,
                    "reason": reason,
                    "wanted": wanted,
                });
                hud::note_mic(&payload);
                let _ = self.app.emit("dictation://mic", payload);
            }
            EngineEvent::DictationPartial {
                profile_id,
                committed,
                volatile,
            } => {
                let _ = self.app.emit(
                    "dictation://partial",
                    json!({ "profileId": profile_id, "committed": committed, "volatile": volatile }),
                );
            }
            EngineEvent::Warning { code, message } => {
                tracing::warn!("engine warning [{code}]: {message}");
                let _ = self.app.emit(
                    "engine://warning",
                    json!({ "code": code, "message": message }),
                );
            }
            EngineEvent::ModelProgress {
                id,
                bytes,
                total,
                bps,
            } => {
                let _ = self.app.emit(
                    "model://progress",
                    json!({ "id": id, "bytes": bytes, "total": total, "bps": bps }),
                );
            }
            EngineEvent::ModelReady { id, path } => {
                let hidden = speakly_engine::models::registry::get(&id).is_some_and(|m| m.hidden);
                if !hidden {
                    let state = self.app.state::<SettingsState>();
                    let mut settings = state.0.lock().unwrap();
                    let scale_default = id != "he-turbo";
                    let entry = settings
                        .models
                        .entry(id.clone())
                        .or_insert_with(|| ModelEntry {
                            path: String::new(),
                            scale_audio_ctx: scale_default,
                        });
                    entry.path = path.clone();
                    crate::settings::save(&self.app, &settings);
                }
                tracing::info!("model {id} installed at {path}");
                let _ = self
                    .app
                    .emit("model://ready", json!({ "id": id, "path": path }));
            }
            EngineEvent::ModelError { id, message } => {
                tracing::warn!("model {id} download failed: {message}");
                let _ = self
                    .app
                    .emit("model://error", json!({ "id": id, "message": message }));
            }
            EngineEvent::JobProgress { id, stage, pct } => {
                let _ = self.app.emit(
                    "job://progress",
                    json!({ "id": id, "stage": stage, "pct": pct }),
                );
            }
            EngineEvent::JobSegment { id, segment } => {
                crate::jobs_state::on_segment(&self.app, &id, &segment);
                let _ = self.app.emit(
                    "job://segment",
                    json!({ "id": id, "segment": {
                        "startMs": segment.start_ms,
                        "endMs": segment.end_ms,
                        "speaker": segment.speaker,
                        "text": segment.text,
                    }}),
                );
            }
            EngineEvent::JobDone { id, duration_ms } => {
                crate::jobs_state::on_terminal(&self.app, &id, Some(duration_ms));
                let _ = self
                    .app
                    .emit("job://done", json!({ "id": id, "durationMs": duration_ms }));
            }
            EngineEvent::JobError { id, message } => {
                crate::jobs_state::on_terminal(&self.app, &id, None);
                let _ = self
                    .app
                    .emit("job://error", json!({ "id": id, "message": message }));
            }
            EngineEvent::JobCancelled { id } => {
                crate::jobs_state::on_terminal(&self.app, &id, None);
                let _ = self.app.emit("job://cancelled", json!({ "id": id }));
            }
            EngineEvent::JobSegmentsRelabeled { id, segments } => {
                crate::jobs_state::replace_segments(&self.app, &id, &segments);
                let _ = self.app.emit(
                    "job://segments-relabeled",
                    json!({ "id": id, "segments": segments_json(&segments) }),
                );
            }
            EngineEvent::MeetingRelabeled {
                session_id,
                segments,
            } => {
                let _ = self.app.emit(
                    "meeting://relabeled",
                    json!({ "sessionId": session_id, "segments": segments_json(&segments) }),
                );
            }
            EngineEvent::MeetingStatus {
                session_id,
                state,
                message,
            } => {
                let _ = self.app.emit(
                    "meeting://status",
                    json!({ "sessionId": session_id, "state": state, "message": message }),
                );
            }
            EngineEvent::MeetingSegment {
                session_id,
                t0_ms,
                t1_ms,
                text,
                source,
            } => {
                let _ = self.app.emit(
                    "meeting://segment",
                    json!({
                        "sessionId": session_id,
                        "t0Ms": t0_ms,
                        "t1Ms": t1_ms,
                        "text": text,
                        "source": source,
                    }),
                );
            }
            EngineEvent::MeetingFinished {
                session_id,
                text,
                duration_ms,
                segments,
            } => {
                // Persist the meeting transcript, then tell the UI it's saved.
                let app = self.app.clone();
                std::thread::spawn(move || {
                    let enabled = {
                        let state = app.state::<SettingsState>();
                        let settings = state.0.lock().unwrap();
                        settings.history.enabled
                    };
                    let mut saved = false;
                    if enabled && !text.is_empty() {
                        if let Some(db) = app.try_state::<crate::db::Db>() {
                            let conn = db.0.lock().unwrap();
                            match crate::db::insert_transcript(
                                &conn,
                                "meeting",
                                None,
                                None,
                                None,
                                duration_ms as i64,
                                &text,
                                None,
                            ) {
                                Ok(transcript_id) => {
                                    saved = true;
                                    if !segments.is_empty() {
                                        if let Err(e) = crate::db::insert_segments(
                                            &conn,
                                            transcript_id,
                                            &segments,
                                        ) {
                                            tracing::warn!("meeting segments persist failed: {e}");
                                        }
                                    }
                                    let _ = app.emit(
                                        "meeting://persisted",
                                        json!({ "sessionId": session_id, "transcriptId": transcript_id }),
                                    );
                                }
                                Err(e) => tracing::warn!("meeting persist failed: {e}"),
                            }
                        }
                    }
                    let _ = app.emit(
                        "meeting://finished",
                        json!({ "sessionId": session_id, "saved": saved, "durationMs": duration_ms }),
                    );
                });
            }
            EngineEvent::TranscriptReady {
                profile_id,
                text,
                utterance_ms,
                decode_ms,
                latency_ms,
            } => {
                let (auto_paste, restore, translate_cfg) = {
                    let state = self.app.state::<SettingsState>();
                    let settings = state.0.lock().unwrap();
                    settings
                        .profile(&profile_id)
                        .map(|p| (p.auto_paste, p.restore_clipboard, p.translate.clone()))
                        .unwrap_or((true, true, None))
                };

                // AI stage: refine (clean up dictation), translate, or both —
                // one provider call either way. Runs on this engine thread,
                // never the main thread. Any failure pastes the raw transcript.
                let mut final_text = text.clone();
                let mut translated = false;
                let mut refined = false;
                let mut translated_provider: Option<String> = None;
                let mut translate_ms: Option<u64> = None;
                if let Some(cfg) = translate_cfg.filter(|c| c.enabled || c.refine) {
                    let phase = if cfg.enabled {
                        "translating"
                    } else {
                        "refining"
                    };
                    self.emit_state(phase, &profile_id);
                    let slug = crate::translation::provider_slug(cfg.provider);
                    let key = crate::keychain::get_key(slug)
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    let is_custom = matches!(
                        cfg.provider,
                        speakly_engine_types::TranslationProvider::Custom
                    );
                    if key.is_empty() && !is_custom {
                        let _ = self.app.emit(
                            "engine://warning",
                            json!({
                                "code": "translate",
                                "message": format!("No API key saved for {slug} — pasted the raw transcript"),
                            }),
                        );
                    } else {
                        let t0 = std::time::Instant::now();
                        match crate::translation::translate(&cfg, &key, &final_text) {
                            Ok(t) => {
                                let ms = t0.elapsed().as_millis() as u64;
                                translate_ms = Some(ms);
                                let before = final_text.chars().count();
                                let after = t.chars().count();
                                tracing::info!(
                                    "ai stage ({}{}) via {slug}: {before} → {after} chars in {ms} ms",
                                    if cfg.refine { "refine" } else { "" },
                                    if cfg.enabled { "+translate" } else { "" },
                                );
                                // Cleanup must never swallow the message. Losing
                                // half of a long dictation is a provider failure,
                                // not an edit, so keep what was actually said.
                                let gutted = before > 200 && after * 2 < before;
                                if gutted && !cfg.enabled {
                                    tracing::warn!(
                                        "refine returned {after} chars for {before} — keeping the raw transcript"
                                    );
                                    let _ = self.app.emit(
                                        "engine://warning",
                                        json!({
                                            "code": "refine",
                                            "message": "Cleanup returned far less text than was dictated — pasted the raw transcript",
                                        }),
                                    );
                                } else {
                                    if gutted {
                                        tracing::warn!(
                                            "translation returned {after} chars for {before} — check the result"
                                        );
                                    }
                                    final_text = t;
                                    translated = cfg.enabled;
                                    refined = cfg.refine;
                                    translated_provider = Some(slug.to_string());
                                }
                            }
                            Err(e) => {
                                translate_ms = Some(t0.elapsed().as_millis() as u64);
                                tracing::warn!("translation failed: {e}");
                                let _ = self.app.emit(
                                    "engine://warning",
                                    json!({
                                        "code": "translate",
                                        "message": format!("{e} — pasted the raw transcript"),
                                    }),
                                );
                            }
                        }
                    }
                }

                self.emit_state("pasting", &profile_id);

                let app = self.app.clone();
                let pid = profile_id.clone();
                let _ = self.app.run_on_main_thread(move || {
                    let outcome = if auto_paste {
                        paste_text(&app, &final_text, restore)
                    } else {
                        PasteOutcome::ClipboardOnly
                    };
                    let (phase, note) = match outcome {
                        PasteOutcome::Pasted => ("pasted", None),
                        PasteOutcome::ClipboardOnly => (
                            "copied",
                            Some("Copied — press ⌘V to paste (grant Accessibility for auto-paste)"),
                        ),
                        PasteOutcome::Failed(e) => {
                            tracing::warn!("paste failed: {e}");
                            ("copied", Some("Paste failed — text is on the clipboard"))
                        }
                    };
                    // Persist the finished dictation (history); the source text
                    // is the transcript, the translation rides along.
                    let translated_for_db = translated_provider
                        .as_ref()
                        .map(|p| (final_text.clone(), p.clone()));
                    crate::db::persist_dictation(
                        &app,
                        &pid,
                        &text,
                        utterance_ms,
                        translated_for_db,
                    );
                    tray::set_state(&app, "idle");
                    crate::sound::play(&app, crate::sound::Cue::Done);
                    let _ = app.emit(
                        "dictation://final",
                        json!({
                            "profileId": pid,
                            "text": final_text,
                            "phase": phase,
                            "note": note,
                            "utteranceMs": utterance_ms,
                            "decodeMs": decode_ms,
                            "latencyMs": latency_ms,
                            "translateMs": translate_ms,
                            "translated": translated,
                            "refined": refined,
                        }),
                    );
                    let _ = app.emit(
                        "dictation://state",
                        json!({ "phase": phase, "profileId": pid }),
                    );
                    schedule_idle(&app, pid, 1_400);
                });
            }
        }
    }
}

/// After a terminal phase, return the HUD/UI to idle shortly — unless another
/// dictation has begun in the meantime.
///
/// One of these is armed at the end of every dictation and nothing cancels
/// them, so a session started inside the delay (0.9-4.5s, and dictating twice
/// in a row is the normal case) used to have its pill hidden out from under
/// it while it was still recording: audio captured, transcript pasted, but
/// nothing on screen from the second dictation onwards.
///
/// The check belongs here, inside the UI closure, rather than before the
/// dispatch: on the main thread it is ordered against the `show` a new
/// session queues, so neither arrival order can leave the pill wrong.
fn schedule_idle(app: &AppHandle, profile_id: String, delay_ms: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        on_ui(&app, move |app| {
            if idle_if_finished(&app) {
                let _ = app.emit(
                    "dictation://state",
                    json!({ "phase": "idle", "profileId": profile_id }),
                );
            }
        });
    });
}

/// camelCase JSON for segment arrays crossing to the frontend.
fn segments_json(segments: &[speakly_engine_types::Segment]) -> serde_json::Value {
    json!(segments
        .iter()
        .map(|s| {
            json!({
                "startMs": s.start_ms,
                "endMs": s.end_ms,
                "speaker": s.speaker,
                "text": s.text,
            })
        })
        .collect::<Vec<_>>())
}
