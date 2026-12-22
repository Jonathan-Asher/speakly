import { useEffect } from "react";
import { strings } from "../../lib/strings";
import type { DictationMicEvent, DictationPhase } from "../../ipc/events";
import { attachDictationEvents, useDictationStore } from "../../stores/dictation";

declare global {
  interface Window {
    /** Set by the app when it rebuilds this window mid-dictation. */
    __SPEAKLY_HUD_STATE__?: {
      phase: DictationPhase;
      profileId: string;
      mic?: DictationMicEvent | null;
    } | null;
  }
}

/**
 * The recording pill. Lives in its own tiny always-on-top non-activating
 * window; states are driven by `dictation://state` engine events.
 */
export function HudPill() {
  useEffect(() => {
    // A rebuilt pill missed the state event that showed it; start from the
    // state the app handed over instead of idle.
    const seed = window.__SPEAKLY_HUD_STATE__;
    if (seed) {
      useDictationStore.setState({
        phase: seed.phase,
        profileId: seed.profileId,
        mic: seed.mic ?? null,
      });
    }
    attachDictationEvents();
  }, []);
  const phase = useDictationStore((s) => s.phase);
  const warning = useDictationStore((s) => s.warning);
  const partial = useDictationStore((s) => s.partial);
  const mic = useDictationStore((s) => s.mic);
  const hasPartial = !!partial && (partial.committed !== "" || partial.volatile !== "");
  // Only while listening: the one moment it matters which microphone is on.
  const recordingFrom = phase === "listening" ? mic : null;

  return (
    <div className="flex h-screen items-end justify-center bg-transparent pb-1">
      <div className="flex items-center gap-2.5 rounded-full bg-neutral-900/90 px-4 py-2 text-white shadow-lg backdrop-blur">
        {phase === "listening" && (
          <>
            <span className="relative flex size-2.5 shrink-0">
              <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-red-400 opacity-75" />
              <span className="relative inline-flex size-2.5 rounded-full bg-red-500" />
            </span>
            {hasPartial ? (
              // dir=auto + flex-end keeps the *end* of the transcript visible
              // for both LTR and RTL text as it grows.
              <div
                dir="auto"
                className={`flex ${recordingFrom ? "max-w-[250px]" : "max-w-[400px]"} justify-end overflow-hidden`}
              >
                <span
                  className="text-sm font-medium whitespace-nowrap"
                  style={{ unicodeBidi: "plaintext" }}
                >
                  {partial.committed}
                  {partial.committed && partial.volatile ? " " : ""}
                  {partial.volatile && (
                    <span className="italic text-neutral-400">{partial.volatile}</span>
                  )}
                </span>
              </div>
            ) : (
              <span className="text-sm font-medium">
                {strings.hud.listening}
                <span className="ms-2 text-xs font-normal text-neutral-500">esc cancels</span>
              </span>
            )}
            {recordingFrom && <MicHint mic={recordingFrom} />}
          </>
        )}
        {(phase === "transcribing" || phase === "pasting") && (
          <>
            <span className="size-3 animate-spin rounded-full border-2 border-neutral-500 border-t-white" />
            <span className="text-sm font-medium">{strings.hud.transcribing}</span>
          </>
        )}
        {phase === "refining" && (
          <>
            <span className="size-3 animate-spin rounded-full border-2 border-violet-400 border-t-white" />
            <span className="text-sm font-medium">{strings.hud.refining}</span>
          </>
        )}
        {phase === "translating" && (
          <>
            <span className="size-3 animate-spin rounded-full border-2 border-indigo-400 border-t-white" />
            <span className="text-sm font-medium">{strings.hud.translating}</span>
          </>
        )}
        {phase === "pasted" && (
          <>
            <span className="text-emerald-400">✓</span>
            <span className="text-sm font-medium">{strings.hud.pasted}</span>
          </>
        )}
        {phase === "cancelled" && (
          <>
            <span className="text-neutral-400">✕</span>
            <span className="text-sm font-medium">{strings.hud.cancelled}</span>
          </>
        )}
        {phase === "copied" && (
          <>
            <span className="text-amber-300">⧉</span>
            <span className="text-sm font-medium">Copied — press ⌘V</span>
          </>
        )}
        {phase === "error" && (
          <>
            <span className="text-red-400">!</span>
            <span className="max-w-[380px] truncate text-sm font-medium">
              {warning ?? "Something went wrong"}
            </span>
          </>
        )}
        {phase === "idle" && <span className="text-sm text-neutral-400">…</span>}
      </div>
    </div>
  );
}

/** The microphone recording, in small print. Once Right ⌘ asked for the
 * second one it becomes a tag: grey while it opens, green once it records,
 * amber when it could not be used. */
function MicHint({ mic }: { mic: DictationMicEvent }) {
  const wanted = shortMicName(mic.wanted ?? "Second microphone");
  // The status sits outside the part that truncates: a long device name may
  // be cut short, but "unavailable" must never be — cut, it reads the same
  // as the still-opening state.
  const [look, name, status] =
    mic.second === null
      ? ["font-normal text-neutral-400", shortMicName(mic.name), ""]
      : mic.second === "live"
        ? ["rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-300", shortMicName(mic.name), ""]
        : mic.second === "failed"
          ? ["rounded-full bg-amber-500/15 px-2 py-0.5 text-amber-300", wanted, "unavailable"]
          : ["animate-pulse rounded-full bg-white/10 px-2 py-0.5 text-neutral-300", `${wanted}…`, ""];
  return (
    <span className={`flex max-w-[150px] shrink-0 items-center gap-1 text-xs font-medium ${look}`}>
      <MicIcon />
      <span className="truncate">{name}</span>
      {status && <span className="shrink-0">{status}</span>}
    </span>
  );
}

function MicIcon() {
  return (
    <svg
      viewBox="0 0 16 16"
      aria-hidden
      className="size-3 shrink-0"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
    >
      <rect x="5.5" y="1.5" width="5" height="8.5" rx="2.5" />
      <path d="M3 7.5a5 5 0 0 0 10 0M8 12.5v2" />
    </svg>
  );
}

/** "Jonathan’s iPhone Microphone" is "iPhone" in the pill: the owner and the
 * word "Microphone" only take room from what tells the devices apart. */
function shortMicName(name: string) {
  const short = name.replace(/\s+microphone$/i, "").replace(/^\S+['’]s\s+/, "");
  return short || name;
}
