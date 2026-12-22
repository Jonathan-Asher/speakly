//! Push-to-talk orchestration: arm capture on key-down, accumulate native-rate
//! mono audio, stream live partial transcripts while speaking, and on key-up
//! decode only the uncommitted tail. The app layer owns what happens to the
//! text (translate, paste, persist).
//!
//! A dictation can move to a second microphone part-way through (Right ⌘ held
//! with the hotkey). It always starts on the usual microphone — instantly, as
//! ever — and the second one opens alongside, taking over the moment it is
//! live. That ordering is the point: an iPhone over Continuity takes seconds
//! to open, and tens of seconds to fail when the phone is out of reach, and
//! neither may cost the user the start of a sentence or the dictation itself.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver};

use crate::audio::capture::{self, CaptureService, Mic, Request};
use crate::audio::resample::resample_to_16k;
use crate::stt::session::SessionState;
use crate::stt::{scaled_audio_ctx, DecodeRequest, SttService};
use crate::vad::{speech_bounds, SileroVad, VadEngine};
use crate::{EngineEvent, EventSink, Phase, SecondMic};

/// Everything the engine needs to run one dictation, resolved by the app layer
/// from the active profile + settings.
#[derive(Clone)]
pub struct DictationSpec {
    pub profile_id: String,
    pub language: String,
    pub model_id: String,
    pub model_path: String,
    /// Scale down the encoder context for speed (validated per model).
    pub scale_audio_ctx: bool,
    /// Microphones to record from, best first; empty means the OS default.
    pub mic_priority: Vec<String>,
    /// Silero ggml file for live segmentation + silence trimming; `None`
    /// (not yet downloaded) degrades gracefully to final-only behavior.
    pub vad_model_path: Option<String>,
}

const MIN_UTTERANCE_SECS: f32 = 0.4;
/// Don't bother decoding a partial window shorter than this.
const MIN_PARTIAL_SECS: f32 = 0.7;
/// Committed boundaries shorter than this stay volatile.
const MIN_COMMIT_SECS: f32 = 0.5;

/// Ticker/finalize shared state; the ticker exits before finalize touches it.
struct SessionShared {
    state: SessionState,
    vad: Option<SileroVad>,
    /// Stale flag of the most recently queued volatile decode.
    pending_stale: Option<Arc<AtomicBool>>,
}

struct Active {
    /// Tells this session from the next, so a second microphone that finishes
    /// opening after its dictation ended knows not to take over.
    id: u64,
    spec: Arc<Mutex<DictationSpec>>,
    buffer: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    started: Instant,
    ticker_stop: Arc<AtomicBool>,
    shared: Arc<Mutex<SessionShared>>,
    ticker: Option<JoinHandle<()>>,
    /// The device recording right now, for the events that name it.
    mic: String,
    /// The usual microphone's audio counts while this is set. It clears the
    /// moment a second microphone takes over.
    usual_open: Arc<AtomicBool>,
    /// Where a switch to the second microphone stands; `None` until one is
    /// asked for, which happens at most once per dictation.
    second: Option<SecondMic>,
}

/// Which of a dictation's captures reported a device switch.
#[derive(Clone, Copy)]
enum Leg {
    Usual,
    Second,
}

/// What arrived while a session's microphone was still opening, to be applied
/// the moment it goes live. Opening can take seconds — an iPhone reached over
/// Continuity is the worst case — and a key release, a growing combination or
/// an Esc can all land inside that window.
#[derive(Default)]
struct Pending {
    retarget: Option<DictationSpec>,
    end: Option<End>,
    /// Second microphone asked for before the usual one was open.
    second: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Stop,
    Cancel,
}

impl Pending {
    /// Cancel outranks a stop already recorded: Esc means discard the
    /// recording, whatever the key release asked for a moment earlier.
    fn record_end(&mut self, end: End) {
        if self.end.is_none() || end == End::Cancel {
            self.end = Some(end);
        }
    }
}

pub struct DictationEngine {
    capture: Arc<dyn Mic>,
    /// The second microphone opens on a capture thread of its own, so however
    /// long it takes the usual one stays free to record — and to start the
    /// next dictation.
    second: Arc<dyn Mic>,
    stt: SttService,
    sink: Arc<dyn EventSink>,
    /// Shared with the thread waiting on a second microphone, which checks the
    /// session again under this lock before letting it take over.
    active: Arc<Mutex<Option<Active>>>,
    /// Profile of a session whose microphone is still opening. `active` is
    /// still `None` then, but a session is on its way and every caller must
    /// treat it as one.
    ///
    /// Lock order is `active` → `starting` → `pending`; never the reverse.
    starting: Mutex<Option<String>>,
    pending: Mutex<Pending>,
    next_id: AtomicU64,
}

impl DictationEngine {
    pub fn new(stt: SttService, sink: Arc<dyn EventSink>) -> Self {
        Self::with_mics(
            Arc::new(CaptureService::spawn()),
            Arc::new(CaptureService::spawn()),
            stt,
            sink,
        )
    }

    fn with_mics(
        capture: Arc<dyn Mic>,
        second: Arc<dyn Mic>,
        stt: SttService,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            capture,
            second,
            stt,
            sink,
            active: Arc::new(Mutex::new(None)),
            starting: Mutex::new(None),
            pending: Mutex::new(Pending::default()),
            next_id: AtomicU64::new(0),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.lock().unwrap().is_some() || self.starting.lock().unwrap().is_some()
    }

    /// Profile of the running session, or of one whose microphone is still
    /// opening — a session being born counts, or the key release that ends it
    /// would be dropped for having nothing to stop.
    pub fn active_profile_id(&self) -> Option<String> {
        let live = self
            .active
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.spec.lock().unwrap().profile_id.clone());
        live.or_else(|| self.starting.lock().unwrap().clone())
    }

    /// Swap the running session's profile in place — the combination evolved
    /// (e.g. a held ⌥ grew into ⌥Space). Audio keeps recording; partials use
    /// the new spec from the next tick; the final decode uses it outright.
    /// Returns false when no session is active.
    pub fn retarget(&self, spec: DictationSpec) -> bool {
        let active = self.active.lock().unwrap();
        let Some(active) = active.as_ref() else {
            drop(active);
            // The combination grew while the microphone was still opening;
            // the starter applies this as soon as there is a session.
            if self.starting.lock().unwrap().is_some() {
                self.pending.lock().unwrap().retarget = Some(spec);
                return true;
            }
            return false;
        };
        let profile_id = spec.profile_id.clone();
        *active.spec.lock().unwrap() = spec;
        {
            // Whatever the streaming partials already committed was decoded
            // with the previous profile's model and language — keeping it would
            // paste Hebrew for speech the user wanted transcribed in English.
            // Drop it so the final decode re-runs the whole utterance under the
            // new profile, and discard any partial still in flight.
            let mut shared = active.shared.lock().unwrap();
            shared.state.reset_transcript();
            if let Some(stale) = shared.pending_stale.take() {
                stale.store(true, Ordering::Relaxed);
            }
        }
        self.sink.emit(EngineEvent::DictationState {
            phase: Phase::Listening,
            profile_id,
        });
        true
    }

    pub fn start(&self, spec: DictationSpec) {
        // Claim the slot, then let go of every lock before touching the
        // microphone. Opening one blocks for as long as the device takes —
        // seconds, for an iPhone over Continuity — and holding `active`
        // across that stalls is_active/stop/cancel/retarget with it. Those
        // are called straight from the event-tap callback, and macOS disables
        // a tap that stops responding, so the key release never arrives and
        // the recording runs on as if it were a toggle.
        {
            let active = self.active.lock().unwrap();
            let mut starting = self.starting.lock().unwrap();
            if active.is_some() || starting.is_some() {
                return;
            }
            *starting = Some(spec.profile_id.clone());
            *self.pending.lock().unwrap() = Pending::default();
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = unbounded::<Vec<f32>>();
        let (switch_tx, switches) = unbounded::<String>();
        let opened = capture::open(
            &*self.capture,
            tx,
            Request::usual(spec.mic_priority.clone()).reporting_switches(switch_tx),
        );
        let opened = match opened {
            Ok(opened) => opened,
            Err(e) => {
                *self.starting.lock().unwrap() = None;
                let message = if e.contains("no input device") {
                    "No microphone found — connect one and try again".to_string()
                } else {
                    format!(
                        "Couldn't open the microphone ({e}). If access was denied, enable \
                         Speakly under System Settings → Privacy & Security → Microphone."
                    )
                };
                self.sink.emit(EngineEvent::Warning {
                    code: "mic".into(),
                    message,
                });
                self.sink.emit(EngineEvent::DictationState {
                    phase: Phase::Error,
                    profile_id: spec.profile_id.clone(),
                });
                return;
            }
        };

        let sample_rate = opened.rate;
        let buffer = Arc::new(Mutex::new(Vec::<f32>::new()));
        let usual_open = Arc::new(AtomicBool::new(true));
        spawn_collector(rx, Arc::clone(&buffer), Arc::clone(&usual_open));

        let ticker_stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(SessionShared {
            state: SessionState::new(),
            vad: None,
            pending_stale: None,
        }));
        let spec = Arc::new(Mutex::new(spec));
        let ticker = {
            let spec = Arc::clone(&spec);
            let buffer = Arc::clone(&buffer);
            let stop = Arc::clone(&ticker_stop);
            let shared = Arc::clone(&shared);
            let stt = self.stt.clone();
            let sink = Arc::clone(&self.sink);
            std::thread::Builder::new()
                .name("speakly-partials".into())
                .spawn(move || ticker_loop(spec, buffer, sample_rate, stop, shared, stt, sink))
                .expect("spawn partial ticker")
        };

        let profile_id = spec.lock().unwrap().profile_id.clone();
        self.sink.emit(EngineEvent::DictationState {
            phase: Phase::Listening,
            profile_id: profile_id.clone(),
        });
        self.sink.emit(EngineEvent::Microphone {
            profile_id,
            name: opened.name.clone(),
            second: None,
        });
        // Re-acquire only now that the device is open and everything is built.
        *self.active.lock().unwrap() = Some(Active {
            id,
            spec,
            buffer,
            sample_rate,
            started: Instant::now(),
            ticker_stop,
            shared,
            ticker: Some(ticker),
            mic: opened.name,
            usual_open,
            second: None,
        });
        *self.starting.lock().unwrap() = None;
        self.watch_switches(id, Leg::Usual, switches);

        // Honour whatever landed while the microphone was opening, in the
        // order it would have taken effect.
        let pending = std::mem::take(&mut *self.pending.lock().unwrap());
        if let Some(spec) = pending.retarget {
            self.retarget(spec);
        }
        match pending.end {
            Some(End::Stop) => self.stop(),
            Some(End::Cancel) => self.cancel(),
            // Not worth opening a second microphone for a dictation that is
            // already over.
            None => {
                if let Some(priority) = pending.second {
                    self.use_second_mic(priority);
                }
            }
        }
    }

    /// Move the dictation to the first connected microphone in `priority`.
    ///
    /// The usual microphone keeps recording while the second one opens and
    /// stops the moment it takes over, so nothing said in between is lost. If
    /// the second cannot be used, the dictation simply stays where it is.
    /// Asked for before the usual microphone is open, it waits for it; asked
    /// for twice, it opens once.
    pub fn use_second_mic(&self, priority: Vec<String>) {
        let mut guard = self.active.lock().unwrap();
        let Some(session) = guard.as_mut() else {
            drop(guard);
            if self.starting.lock().unwrap().is_some() {
                self.pending.lock().unwrap().second = Some(priority);
            }
            return;
        };
        if session.second.is_some() {
            return;
        }
        session.second = Some(SecondMic::Opening);

        let (tx, rx) = unbounded::<Vec<f32>>();
        let (switch_tx, switches) = unbounded::<String>();
        let second_open = Arc::new(AtomicBool::new(false));
        spawn_collector(rx, Arc::clone(&session.buffer), Arc::clone(&second_open));
        let (profile_id, usual) = {
            let spec = session.spec.lock().unwrap();
            (spec.profile_id.clone(), spec.mic_priority.clone())
        };
        // Queued while holding `active`: `stop` and `cancel` take that lock
        // before queuing their own stop for the second microphone, so it always
        // lands after this open, and closes it even if the dictation ends first.
        let reply = self.second.request(
            tx,
            Request::second(priority, usual, session.sample_rate).reporting_switches(switch_tx),
        );
        if let Err(e) = &reply {
            session.second = Some(SecondMic::Failed(e.clone()));
        }
        let id = session.id;
        let usual_name = session.mic.clone();
        drop(guard);

        let reply = match reply {
            Ok(reply) => reply,
            Err(e) => {
                self.sink.emit(EngineEvent::Microphone {
                    profile_id,
                    name: usual_name,
                    second: Some(SecondMic::Failed(e)),
                });
                return;
            }
        };
        tracing::info!(
            "second microphone asked for — '{usual_name}' keeps recording while it opens"
        );
        self.sink.emit(EngineEvent::Microphone {
            profile_id,
            name: usual_name,
            second: Some(SecondMic::Opening),
        });
        self.watch_switches(id, Leg::Second, switches);

        let active = Arc::clone(&self.active);
        let capture = Arc::clone(&self.capture);
        let sink = Arc::clone(&self.sink);
        let asked = Instant::now();
        std::thread::Builder::new()
            .name("speakly-second-mic".into())
            .spawn(move || {
                let outcome = reply
                    .recv()
                    .unwrap_or_else(|_| Err("capture thread gone".into()));
                let mut guard = active.lock().unwrap();
                let Some(session) = guard.as_mut().filter(|a| a.id == id) else {
                    // The dictation ended first. The stop it queued runs right
                    // after this open and closes the microphone again.
                    tracing::info!("second microphone finished opening after its dictation ended");
                    return;
                };
                let profile_id = session.spec.lock().unwrap().profile_id.clone();
                let event = match outcome {
                    Ok(opened) => {
                        session.usual_open.store(false, Ordering::SeqCst);
                        second_open.store(true, Ordering::SeqCst);
                        capture.stop();
                        tracing::info!(
                            "second microphone '{}' took over from '{}' after {} ms",
                            opened.name,
                            session.mic,
                            asked.elapsed().as_millis()
                        );
                        session.mic = opened.name.clone();
                        session.second = Some(SecondMic::Live);
                        EngineEvent::Microphone {
                            profile_id,
                            name: opened.name,
                            second: Some(SecondMic::Live),
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            "second microphone could not be used ({e}) after {} ms — staying on '{}'",
                            asked.elapsed().as_millis(),
                            session.mic
                        );
                        session.second = Some(SecondMic::Failed(e.clone()));
                        EngineEvent::Microphone {
                            profile_id,
                            name: session.mic.clone(),
                            second: Some(SecondMic::Failed(e)),
                        }
                    }
                };
                drop(guard);
                sink.emit(event);
            })
            .expect("spawn second microphone");
    }

    /// Tell the UI when a disconnect moves dictation `id` onto another device,
    /// so the microphone it shows is always the one recording. Ends when that
    /// capture stops and drops its end of `switches`.
    fn watch_switches(&self, id: u64, leg: Leg, switches: Receiver<String>) {
        let active = Arc::clone(&self.active);
        let sink = Arc::clone(&self.sink);
        std::thread::Builder::new()
            .name("speakly-mic-switches".into())
            .spawn(move || {
                while let Ok(name) = switches.recv() {
                    let mut guard = active.lock().unwrap();
                    let Some(session) = guard.as_mut().filter(|a| a.id == id) else {
                        return;
                    };
                    match leg {
                        // Handed over already: the usual microphone is closed.
                        Leg::Usual if !session.usual_open.load(Ordering::SeqCst) => continue,
                        Leg::Usual => {}
                        // The second microphone dropped out, and its capture
                        // fell back to the usual list.
                        Leg::Second => {
                            session.second = Some(SecondMic::Failed("it disconnected".into()))
                        }
                    }
                    session.mic = name.clone();
                    let event = EngineEvent::Microphone {
                        profile_id: session.spec.lock().unwrap().profile_id.clone(),
                        name,
                        second: session.second.clone(),
                    };
                    drop(guard);
                    sink.emit(event);
                }
            })
            .expect("spawn microphone switch watcher");
    }

    /// The audio recorded so far in the running dictation.
    #[cfg(test)]
    fn recorded(&self) -> Vec<f32> {
        self.active
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.buffer.lock().unwrap().clone())
            .unwrap_or_default()
    }

    /// Key-up: stop capture and transcribe on a worker thread. Emits
    /// `TranscriptReady` (or a warning + `Idle`) when done.
    pub fn stop(&self) {
        let Some(active) = self.active.lock().unwrap().take() else {
            self.defer_end(End::Stop);
            return;
        };
        self.capture.stop();
        if active.second.is_some() {
            self.second.stop();
        }
        signal_ticker(&active);

        let sink = Arc::clone(&self.sink);
        let stt = self.stt.clone();
        std::thread::Builder::new()
            .name("speakly-finalize".into())
            .spawn(move || finalize(active, stt, sink))
            .expect("spawn finalize");
    }

    pub fn cancel(&self) {
        let Some(active) = self.active.lock().unwrap().take() else {
            self.defer_end(End::Cancel);
            return;
        };
        self.capture.stop();
        if active.second.is_some() {
            self.second.stop();
        }
        signal_ticker(&active);
        self.sink.emit(EngineEvent::DictationState {
            phase: Phase::Cancelled,
            profile_id: active.spec.lock().unwrap().profile_id.clone(),
        });
        // The ticker holds only Arcs; it exits on its own after the signal.
    }

    /// Record an end requested before the session went live, so the starter
    /// can apply it. A no-op when nothing is starting either — then there was
    /// genuinely nothing to end.
    fn defer_end(&self, end: End) {
        if self.starting.lock().unwrap().is_none() {
            return;
        }
        self.pending.lock().unwrap().record_end(end);
    }
}

/// Add a capture's chunks to the recording while `open` is set. Ends when the
/// capture stops and its stream, with the sender, drops.
fn spawn_collector(rx: Receiver<Vec<f32>>, buffer: Arc<Mutex<Vec<f32>>>, open: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("speakly-collect".into())
        .spawn(move || {
            while let Ok(chunk) = rx.recv() {
                if open.load(Ordering::SeqCst) {
                    buffer.lock().unwrap().extend_from_slice(&chunk);
                }
            }
        })
        .expect("spawn collector");
}

/// Flag the in-queue partial as superseded and tell the ticker to wind down.
fn signal_ticker(active: &Active) {
    if let Some(stale) = active.shared.lock().unwrap().pending_stale.take() {
        stale.store(true, Ordering::Relaxed);
    }
    active.ticker_stop.store(true, Ordering::Relaxed);
}

fn decode_window(
    stt: &SttService,
    spec: &DictationSpec,
    audio: &[f32],
    stale: Option<Arc<AtomicBool>>,
) -> Result<crate::stt::DecodeOutcome, String> {
    let audio_ctx = spec.scale_audio_ctx.then(|| scaled_audio_ctx(audio.len()));
    stt.decode(DecodeRequest {
        model_id: spec.model_id.clone(),
        model_path: spec.model_path.clone(),
        language: spec.language.clone(),
        audio: audio.to_vec(),
        audio_ctx,
        with_timestamps: false,
        drop_if_stale: stale,
    })
}

/// Streaming partials: every tick, commit any VAD-closed speech and decode the
/// open tail as volatile text. Committed text never changes afterwards.
fn ticker_loop(
    spec: Arc<Mutex<DictationSpec>>,
    buffer: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<SessionShared>>,
    stt: SttService,
    sink: Arc<dyn EventSink>,
) {
    let vad_path = spec.lock().unwrap().vad_model_path.clone();
    if let Some(path) = &vad_path {
        match SileroVad::load(path) {
            Ok(vad) => shared.lock().unwrap().vad = Some(vad),
            Err(e) => tracing::warn!("dictation VAD unavailable: {e}"),
        }
    }

    let min_partial = (MIN_PARTIAL_SECS * 16_000.0) as usize;
    let min_commit = (MIN_COMMIT_SECS * 16_000.0) as usize;
    let mut last_tick = Instant::now();

    loop {
        std::thread::sleep(Duration::from_millis(50));
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let (tick_ms, disabled) = {
            let sh = shared.lock().unwrap();
            (sh.state.tick_ms, sh.state.partials_disabled)
        };
        if disabled || last_tick.elapsed() < Duration::from_millis(tick_ms) {
            continue;
        }
        last_tick = Instant::now();
        // Fresh snapshot: a retarget (combination change) applies from the
        // next tick onward.
        let tick_spec = spec.lock().unwrap().clone();

        let native = buffer.lock().unwrap().clone();
        if (native.len() as f32 / sample_rate as f32) < MIN_PARTIAL_SECS {
            continue;
        }
        let audio = resample_to_16k(&native, sample_rate);

        // Find a commit boundary in the open window via VAD.
        let (offset, boundary) = {
            let mut sh = shared.lock().unwrap();
            let offset = sh.state.committed_offset().min(audio.len());
            let window = &audio[offset..];
            let boundary = sh
                .vad
                .as_mut()
                .and_then(|vad| vad.analyze(window).ok())
                .and_then(|analysis| analysis.closed.last().map(|s| offset + s.end));
            (offset, boundary)
        };
        if stop.load(Ordering::Relaxed) {
            return;
        }

        // Commit the closed span (its text is now immutable).
        if let Some(boundary) = boundary.filter(|b| *b > offset + min_commit) {
            match decode_window(&stt, &tick_spec, &audio[offset..boundary], None) {
                Ok(out) => {
                    let mut sh = shared.lock().unwrap();
                    sh.state.apply_first_measurement(out.decode_ms);
                    let span_s = (boundary - offset) as f32 / 16_000.0;
                    if sh.state.commit(&out.text, boundary) {
                        tracing::debug!("committed {span_s:.1}s → {} chars", out.text.len());
                    } else {
                        // Left uncommitted on purpose — the final pass retries it.
                        tracing::warn!("closed span of {span_s:.1}s decoded to nothing; keeping its audio for the final pass");
                    }
                }
                Err(e) => tracing::debug!("commit decode failed: {e}"),
            }
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }

        // Decode the open tail as volatile text.
        let offset = shared
            .lock()
            .unwrap()
            .state
            .committed_offset()
            .min(audio.len());
        let tail = &audio[offset..];
        let mut volatile = String::new();
        if tail.len() >= min_partial {
            let stale = Arc::new(AtomicBool::new(false));
            shared.lock().unwrap().pending_stale = Some(Arc::clone(&stale));
            match decode_window(&stt, &tick_spec, tail, Some(stale)) {
                Ok(out) => {
                    let mut sh = shared.lock().unwrap();
                    if let Some(decision) = sh.state.apply_first_measurement(out.decode_ms) {
                        tracing::info!(
                            "first partial decode {} ms → {:?}",
                            out.decode_ms,
                            decision
                        );
                    }
                    volatile = out.text;
                }
                Err(e) if e == "stale" => continue,
                Err(e) => tracing::debug!("partial decode failed: {e}"),
            }
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }

        let committed = shared.lock().unwrap().state.committed_text().to_string();
        if !committed.is_empty() || !volatile.is_empty() {
            sink.emit(EngineEvent::DictationPartial {
                profile_id: tick_spec.profile_id.clone(),
                committed,
                volatile,
            });
        }
    }
}

fn finalize(mut active: Active, stt: SttService, sink: Arc<dyn EventSink>) {
    let key_up = Instant::now();

    sink.emit(EngineEvent::DictationState {
        phase: Phase::Transcribing,
        profile_id: active.spec.lock().unwrap().profile_id.clone(),
    });

    // Give the tail of the capture callback queue a moment to drain, and let
    // the ticker finish its in-flight step (queued partials are stale-dropped).
    std::thread::sleep(Duration::from_millis(60));
    if let Some(handle) = active.ticker.take() {
        let _ = handle.join();
    }

    let Active {
        spec: shared_spec,
        buffer,
        sample_rate,
        started,
        shared,
        ..
    } = active;
    // Snapshot: the combination is settled by key-up; the final profile wins.
    let spec = shared_spec.lock().unwrap().clone();
    let native = std::mem::take(&mut *buffer.lock().unwrap());

    let secs = native.len() as f32 / sample_rate as f32;
    if secs < MIN_UTTERANCE_SECS {
        sink.emit(EngineEvent::Warning {
            code: "too_short".into(),
            message: "Press and hold while speaking".into(),
        });
        sink.emit(EngineEvent::DictationState {
            phase: Phase::Idle,
            profile_id: spec.profile_id,
        });
        return;
    }

    let audio = resample_to_16k(&native, sample_rate);
    let (state, mut vad) = {
        let mut sh = shared.lock().unwrap();
        (std::mem::take(&mut sh.state), sh.vad.take())
    };
    // The live pass is for the on-screen preview ONLY. Its chunk-sized decodes
    // are far worse than one pass over the whole recording — whisper has almost
    // no context in a two-second window, and measurements showed those chunks
    // yielding a couple of characters where a single pass produced full
    // sentences. So the pasted text always comes from one decode of everything.
    // It is nearly free: a minute of audio decodes in about a second here.
    let preview_secs = state.committed_offset().min(audio.len()) as f32 / 16_000.0;
    let preview_chars = state.committed_text().chars().count();
    let tail: &[f32] = &audio;

    // Trim leading/trailing silence (kills key-press noise and
    // silence-hallucinations); pure silence skips the decode entirely.
    let mut trimmed: Option<Vec<f32>> = None;
    let mut tail_is_silence = false;
    if let Some(vad) = vad.as_mut() {
        if let Ok(analysis) = vad.analyze(tail) {
            match speech_bounds(&analysis, tail.len(), 150) {
                Some((s, e)) if e > s => trimmed = Some(tail[s..e].to_vec()),
                _ => tail_is_silence = true,
            }
        }
    }
    let tail: &[f32] = trimmed.as_deref().unwrap_or(tail);

    let min_tail = (0.25 * 16_000.0) as usize;
    let tail_text = if tail_is_silence || tail.len() < min_tail {
        Ok((String::new(), 0u64))
    } else {
        decode_window(&stt, &spec, tail, None).map(|o| (o.text, o.decode_ms))
    };

    match tail_text {
        Ok((tail_text, decode_ms)) => {
            let decoded = tail_text.trim().to_string();
            // Only fall back to the preview if the full decode produced nothing
            // — pasting a rough preview beats pasting nothing at all.
            let full = if decoded.is_empty() && preview_chars > 0 {
                tracing::warn!("full decode came back empty; falling back to the live preview");
                state.committed_text().to_string()
            } else {
                decoded
            };
            tracing::info!(
                "dictation finalised: {:.1}s audio | preview {:.1}s/{} chars | decoded {:.1}s → {} chars | decode {} ms",
                audio.len() as f32 / 16_000.0,
                preview_secs,
                preview_chars,
                tail.len() as f32 / 16_000.0,
                full.chars().count(),
                decode_ms
            );
            if full.is_empty() {
                sink.emit(EngineEvent::Warning {
                    code: "no_speech".into(),
                    message: "No speech detected".into(),
                });
                sink.emit(EngineEvent::DictationState {
                    phase: Phase::Idle,
                    profile_id: spec.profile_id,
                });
            } else {
                sink.emit(EngineEvent::TranscriptReady {
                    profile_id: spec.profile_id,
                    text: full,
                    utterance_ms: (key_up - started).as_millis() as u64,
                    decode_ms,
                    latency_ms: key_up.elapsed().as_millis() as u64,
                });
            }
        }
        Err(e) => {
            sink.emit(EngineEvent::Warning {
                code: "decode".into(),
                message: e,
            });
            sink.emit(EngineEvent::DictationState {
                phase: Phase::Error,
                profile_id: spec.profile_id,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{End, Pending};

    /// A key release during a slow microphone open records a stop, so the
    /// starter can apply it the moment there is a session to apply it to.
    /// Without this the release is dropped and the recording runs on until
    /// the next press, which is what made an iPhone over Continuity behave
    /// as though hold-to-talk were a toggle.
    #[test]
    fn a_release_during_the_open_is_remembered() {
        let mut pending = Pending::default();
        assert_eq!(pending.end, None);
        pending.record_end(End::Stop);
        assert_eq!(pending.end, Some(End::Stop));
    }

    #[test]
    fn escape_outranks_a_release_already_recorded() {
        let mut pending = Pending::default();
        pending.record_end(End::Stop);
        pending.record_end(End::Cancel);
        assert_eq!(
            pending.end,
            Some(End::Cancel),
            "Esc must discard, not paste"
        );
    }

    #[test]
    fn a_release_does_not_downgrade_an_escape() {
        let mut pending = Pending::default();
        pending.record_end(End::Cancel);
        pending.record_end(End::Stop);
        assert_eq!(pending.end, Some(End::Cancel));
    }
}

/// The switch to a second microphone, driven against capture threads that have
/// no microphone behind them. Each feeds chunks of one fixed value, so the
/// recording shows whose audio got in, and the tests decide exactly when an
/// open finishes rather than racing timers — CI machines run late.
#[cfg(test)]
mod second_mic_tests {
    use super::*;
    use crate::audio::capture::Started;
    use crossbeam_channel::{bounded, Sender};

    enum FakeCmd {
        Start {
            out: Sender<Vec<f32>>,
            reply: Sender<Result<Started, String>>,
        },
        Stop,
    }

    /// How a fake microphone's opens go.
    #[derive(Clone, Copy, PartialEq)]
    enum Open {
        /// At once.
        Now,
        /// Each one fails.
        Fails,
        /// Each one waits for `release`, so the test chooses when it finishes.
        Held,
    }

    /// A stand-in capture thread. Like the real one it runs commands in the
    /// order they were queued, so a stop sent during a slow open waits for it.
    struct FakeMic {
        cmd: Sender<FakeCmd>,
        release: Sender<()>,
        /// Where the latest open asked for device switches to be reported.
        switches: Mutex<Option<Sender<String>>>,
        /// Opens begun, finished or not.
        opens: Arc<AtomicU64>,
        /// Stops that closed a live microphone.
        closes: Arc<AtomicU64>,
        feeding: Arc<AtomicBool>,
    }

    impl FakeMic {
        fn new(name: &'static str, level: f32, open: Open) -> Arc<Self> {
            let (cmd, commands) = unbounded::<FakeCmd>();
            let (release, released) = unbounded::<()>();
            let opens = Arc::new(AtomicU64::new(0));
            let closes = Arc::new(AtomicU64::new(0));
            let feeding = Arc::new(AtomicBool::new(false));
            let (thread_opens, thread_closes, thread_feeding) = (
                Arc::clone(&opens),
                Arc::clone(&closes),
                Arc::clone(&feeding),
            );
            std::thread::spawn(move || {
                // The live feeder's stop flag, like the real thread's stream.
                let mut live: Option<Arc<AtomicBool>> = None;
                while let Ok(cmd) = commands.recv() {
                    match cmd {
                        FakeCmd::Start { out, reply } => {
                            thread_opens.fetch_add(1, Ordering::SeqCst);
                            if open == Open::Held {
                                let _ = released.recv();
                            }
                            if let Some(stop) = live.take() {
                                stop.store(true, Ordering::SeqCst);
                            }
                            if open == Open::Fails {
                                thread_feeding.store(false, Ordering::SeqCst);
                                let _ = reply.send(Err("it is not connected".into()));
                                continue;
                            }
                            let stop = Arc::new(AtomicBool::new(false));
                            let feeder_stop = Arc::clone(&stop);
                            std::thread::spawn(move || {
                                while !feeder_stop.load(Ordering::SeqCst) {
                                    if out.send(vec![level; 16]).is_err() {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(2));
                                }
                            });
                            live = Some(stop);
                            thread_feeding.store(true, Ordering::SeqCst);
                            let _ = reply.send(Ok(Started {
                                rate: 16_000,
                                name: name.into(),
                            }));
                        }
                        FakeCmd::Stop => {
                            if let Some(stop) = live.take() {
                                stop.store(true, Ordering::SeqCst);
                                thread_closes.fetch_add(1, Ordering::SeqCst);
                            }
                            thread_feeding.store(false, Ordering::SeqCst);
                        }
                    }
                }
            });
            Arc::new(Self {
                cmd,
                release,
                switches: Mutex::new(None),
                opens,
                closes,
                feeding,
            })
        }

        /// Let one held open finish.
        fn release(&self) {
            let _ = self.release.send(());
        }

        /// Act out the device disconnecting and the capture moving to `to`.
        fn fail_over(&self, to: &str) {
            if let Some(tx) = self.switches.lock().unwrap().as_ref() {
                let _ = tx.send(to.into());
            }
        }

        fn opens(&self) -> u64 {
            self.opens.load(Ordering::SeqCst)
        }

        fn closes(&self) -> u64 {
            self.closes.load(Ordering::SeqCst)
        }

        fn feeding(&self) -> bool {
            self.feeding.load(Ordering::SeqCst)
        }
    }

    impl Mic for FakeMic {
        fn request(
            &self,
            out: Sender<Vec<f32>>,
            request: Request,
        ) -> Result<Receiver<Result<Started, String>>, String> {
            *self.switches.lock().unwrap() = request.on_switch;
            let (reply, outcome) = bounded(1);
            self.cmd
                .send(FakeCmd::Start { out, reply })
                .map_err(|_| "capture thread gone".to_string())?;
            Ok(outcome)
        }

        fn stop(&self) {
            let _ = self.cmd.send(FakeCmd::Stop);
        }
    }

    #[derive(Default)]
    struct Events(Mutex<Vec<EngineEvent>>);

    impl EventSink for Events {
        fn emit(&self, event: EngineEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    impl Events {
        /// Every second-microphone state reported, in order, with the device
        /// named alongside it.
        fn second(&self) -> Vec<(String, SecondMic)> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .filter_map(|e| match e {
                    EngineEvent::Microphone {
                        name,
                        second: Some(state),
                        ..
                    } => Some((name.clone(), state.clone())),
                    _ => None,
                })
                .collect()
        }

        fn states(&self) -> Vec<SecondMic> {
            self.second().into_iter().map(|(_, state)| state).collect()
        }

        /// The latest microphone report: the device named, and the switch.
        fn last_mic(&self) -> Option<(String, Option<SecondMic>)> {
            self.0.lock().unwrap().iter().rev().find_map(|e| match e {
                EngineEvent::Microphone { name, second, .. } => {
                    Some((name.clone(), second.clone()))
                }
                _ => None,
            })
        }
    }

    const USUAL: &str = "MacBook Pro Microphone";
    const PHONE: &str = "Jonathan’s iPhone Microphone";

    fn engine(
        usual: &Arc<FakeMic>,
        second: &Arc<FakeMic>,
        events: &Arc<Events>,
    ) -> Arc<DictationEngine> {
        Arc::new(DictationEngine::with_mics(
            Arc::clone(usual) as Arc<dyn Mic>,
            Arc::clone(second) as Arc<dyn Mic>,
            SttService::spawn(),
            Arc::clone(events) as Arc<dyn EventSink>,
        ))
    }

    fn spec() -> DictationSpec {
        DictationSpec {
            profile_id: "he".into(),
            language: "he".into(),
            model_id: "none".into(),
            model_path: String::new(),
            scale_audio_ctx: false,
            mic_priority: vec!["builtin".into()],
            vad_model_path: None,
        }
    }

    fn phone() -> Vec<String> {
        vec!["phone".into()]
    }

    fn sleep(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting until {what}");
            sleep(5);
        }
    }

    /// The recording as the run of sources it came from: [1.0, 2.0] is the
    /// usual microphone followed by the second, never interleaved.
    fn sources(recording: &[f32]) -> Vec<f32> {
        let mut runs: Vec<f32> = Vec::new();
        for &sample in recording {
            if runs.last() != Some(&sample) {
                runs.push(sample);
            }
        }
        runs
    }

    /// Wait until the running dictation has recorded more than it has now.
    fn wait_for_more_audio(engine: &DictationEngine) {
        let before = engine.recorded().len();
        wait_until("more audio arrives", || engine.recorded().len() > before);
    }

    #[test]
    fn the_second_microphone_takes_over_and_nothing_is_lost() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Held);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        engine.start(spec());
        engine.use_second_mic(phone());
        wait_until("the second microphone starts opening", || {
            second.opens() == 1
        });
        // The usual microphone keeps recording while the second one opens.
        wait_for_more_audio(&engine);
        assert_eq!(sources(&engine.recorded()), vec![1.0]);
        assert_eq!(events.states(), vec![SecondMic::Opening]);

        second.release();
        wait_until("the second microphone takes over", || {
            events.states() == vec![SecondMic::Opening, SecondMic::Live]
        });
        assert_eq!(
            events.second()[1].0,
            PHONE,
            "the event names the device now recording"
        );
        wait_until("its audio arrives", || {
            sources(&engine.recorded()) == vec![1.0, 2.0]
        });
        wait_until("the usual microphone closes", || !usual.feeding());
        wait_for_more_audio(&engine);
        assert_eq!(
            sources(&engine.recorded()),
            vec![1.0, 2.0],
            "nothing from the usual microphone after the handover"
        );

        engine.cancel();
        wait_until("the second microphone closes with the dictation", || {
            !second.feeding()
        });
    }

    #[test]
    fn a_second_microphone_that_cannot_open_leaves_the_dictation_alone() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Fails);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        engine.start(spec());
        engine.use_second_mic(phone());
        wait_until("the failure is reported", || events.states().len() == 2);
        let reported = events.second();
        assert_eq!(reported[0], (USUAL.into(), SecondMic::Opening));
        assert_eq!(
            reported[1],
            (
                USUAL.into(),
                SecondMic::Failed("it is not connected".into())
            ),
            "the dictation is still on the usual microphone, and says why"
        );

        wait_for_more_audio(&engine);
        assert_eq!(sources(&engine.recorded()), vec![1.0]);
        assert!(usual.feeding());
        engine.cancel();
    }

    #[test]
    fn asking_again_opens_the_second_microphone_once() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Held);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        engine.start(spec());
        engine.use_second_mic(phone());
        engine.use_second_mic(phone());
        second.release();
        wait_until("the second microphone takes over", || {
            events.states().contains(&SecondMic::Live)
        });
        engine.use_second_mic(phone());
        assert_eq!(second.opens(), 1);
        assert_eq!(events.states(), vec![SecondMic::Opening, SecondMic::Live]);
        engine.cancel();
    }

    #[test]
    fn a_dictation_that_ends_while_the_second_microphone_opens_closes_it() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Held);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        engine.start(spec());
        engine.use_second_mic(phone());
        wait_until("the second microphone starts opening", || {
            second.opens() == 1
        });
        engine.cancel();
        // The open finishes after the dictation ended. The stop cancel queued
        // runs right after it and closes the microphone it opened.
        second.release();
        wait_until("the late open is closed again", || second.closes() == 1);
        assert!(!second.feeding());
        // Room for the handover thread to (wrongly) act, were it going to.
        sleep(50);
        assert_eq!(
            events.states(),
            vec![SecondMic::Opening],
            "a dictation that is over never switches"
        );
        assert!(!usual.feeding());
    }

    #[test]
    fn asking_before_the_usual_microphone_is_open_switches_once_it_is() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Held);
        let second = FakeMic::new(PHONE, 2.0, Open::Now);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        let starter = {
            let engine = Arc::clone(&engine);
            std::thread::spawn(move || engine.start(spec()))
        };
        wait_until("the usual microphone starts opening", || usual.opens() == 1);
        engine.use_second_mic(phone());
        assert_eq!(
            second.opens(),
            0,
            "nothing opens before the usual microphone"
        );
        usual.release();
        starter.join().unwrap();

        wait_until("the second microphone takes over", || {
            events.states() == vec![SecondMic::Opening, SecondMic::Live]
        });
        wait_until("its audio arrives", || {
            sources(&engine.recorded()) == vec![1.0, 2.0]
        });
        engine.cancel();
    }

    #[test]
    fn a_late_second_microphone_leaves_the_next_dictation_alone() {
        let usual = FakeMic::new(USUAL, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Held);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        // The first dictation asks for the second microphone and is over
        // before it opens.
        engine.start(spec());
        engine.use_second_mic(phone());
        wait_until("its open starts", || second.opens() == 1);
        engine.cancel();

        // The next dictation asks too; its open queues behind the first one's.
        engine.start(spec());
        engine.use_second_mic(phone());
        second.release();
        wait_until("the first dictation's late open is closed", || {
            second.closes() == 1
        });
        wait_until("this dictation's own open starts", || second.opens() == 2);
        // Room for the first dictation's handover thread to (wrongly) act.
        sleep(50);
        assert_eq!(sources(&engine.recorded()), vec![1.0]);
        assert!(
            usual.feeding(),
            "the usual microphone still records this dictation"
        );
        assert_eq!(
            events.states(),
            vec![SecondMic::Opening, SecondMic::Opening]
        );

        second.release();
        wait_until("this dictation's second microphone takes over", || {
            events.states().last() == Some(&SecondMic::Live)
        });
        wait_until("its audio arrives", || {
            sources(&engine.recorded()) == vec![1.0, 2.0]
        });
        assert_eq!(second.opens(), 2);
        engine.cancel();
        wait_until("everything closes", || {
            !second.feeding() && !usual.feeding()
        });
    }

    #[test]
    fn a_microphone_that_drops_out_is_reported_by_its_replacement() {
        const AIRPODS: &str = "Jonathan’s AirPods Pro";
        let usual = FakeMic::new(AIRPODS, 1.0, Open::Now);
        let second = FakeMic::new(PHONE, 2.0, Open::Held);
        let events = Arc::new(Events::default());
        let engine = engine(&usual, &second, &events);

        engine.start(spec());
        assert_eq!(events.last_mic(), Some((AIRPODS.into(), None)));
        // The headset drops off Bluetooth; the capture moves down the list.
        usual.fail_over(USUAL);
        wait_until("the replacement is reported", || {
            events.last_mic() == Some((USUAL.into(), None))
        });

        engine.use_second_mic(phone());
        assert_eq!(
            events.last_mic(),
            Some((USUAL.into(), Some(SecondMic::Opening))),
            "the switch starts from the microphone actually recording"
        );
        second.release();
        wait_until("the second microphone takes over", || {
            events.last_mic() == Some((PHONE.into(), Some(SecondMic::Live)))
        });
        // A late report from the closed usual microphone changes nothing.
        usual.fail_over(AIRPODS);
        // The iPhone drops out; its capture falls back to the usual list.
        second.fail_over(USUAL);
        wait_until("the fallback is reported", || {
            events.last_mic()
                == Some((
                    USUAL.into(),
                    Some(SecondMic::Failed("it disconnected".into())),
                ))
        });
        // Room for the late report to be (wrongly) passed on, were it going to.
        sleep(50);
        let named_airpods = events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, EngineEvent::Microphone { name, .. } if name == AIRPODS))
            .count();
        assert_eq!(
            named_airpods, 1,
            "only the start named the headset; the closed microphone's late report is ignored"
        );
        engine.cancel();
    }
}
