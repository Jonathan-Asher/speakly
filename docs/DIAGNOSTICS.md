# Diagnostics

Everything Speakly does to a dictation leaves a line in the log, so a report
like "it cut my sentence" or "the pill vanished" can be answered from evidence
instead of guesswork.

## Getting the log

**Settings → Diagnostics → Reveal in Finder**, or:

```
~/Library/Logs/Speakly/speakly.log.YYYY-MM-DD
```

Rotated daily. Default level is `info`; every line below is `info` or louder,
so nothing here needs a special build. To turn up the volume for a session:

```
RUST_LOG=debug /Applications/Speakly.app/Contents/MacOS/speakly
```

Running the binary directly like this also puts the log on stderr, which is
the fastest way to watch a reproduction as it happens.

## Reading one dictation

A healthy dictation writes, in order:

| Line | Means |
|---|---|
| `profile <id> on <hotkey>` | at startup: the hotkey registered |
| `side-specific hotkey — <id>` | the tap matched a sided combination |
| `recording from '<name>' at <n> Hz` | which microphone actually opened |
| `pill → screen …, placed at x,y` | where the recording indicator went |
| `first partial decode <ms> ms → …` | the live preview is running |
| `dictation finalised: …` | the summary line — see below |
| `ai stage (refine+translate) via <provider>: <before> → <after> chars` | post-processing |
| `pasting into pid <n>` / `paste delivered` | where the text landed |

### The `dictation finalised` line

This is the one that settles truncation reports. It carries the audio length,
what the live preview had accumulated, and what the final decode produced:

```
dictation finalised: 62.4s audio | preview 58.1s/494 chars | decoded 62.4s → 511 chars | decode 3820 ms
```

Read it as: **`decoded` is what gets pasted.** If `decoded` is much shorter
than `audio`, the decode dropped material. If `decoded` is fine but the pasted
text is short, the loss happened downstream — check the `ai stage` line, whose
`before → after` character counts show exactly what refine/translate did to it.

Two truncation bugs were found this way and both are guarded now: committed
segments no longer advance the offset on empty text, and the final decode
always covers the whole utterance rather than trusting chunk decodes.

## Microphones

Selection is an ordered list (Settings → Microphone). The first connected
entry wins; if none are connected, the OS default is used.

| Line | Means |
|---|---|
| `recording from '<name>' at <n> Hz` | the device that won |
| `none of the N preferred microphones are connected — using the system default` | the whole list was unreachable |
| `capture device '<name>' went away` | CoreAudio reported the device gone |
| `microphone '<a>' disconnected mid-recording — switched to '<b>'` | failover succeeded, the utterance continues |
| `'<name>' runs at <n> Hz; converting to the capture's <m> Hz` | the replacement could not match the original rate, so samples are converted |
| `audio route changed` | the host rerouted us itself; no action needed |
| `microphone '<name>' keeps dropping out — giving up after 3 switches` | failover is capped, to stop a flapping device spinning the capture thread |
| `lid is closed — '<name>' is disabled in clamshell mode, skipping it` | the MacBook's own microphone still shows up with the lid closed but records silence, so it is passed over for the next entry |
| `the lid is closed — the built-in microphone '<name>' is disabled in clamshell mode` | nothing else in the list was connected, so the dictation fails rather than record silence |

The lid state comes from `AppleClamshellState` in the IORegistry
(`ioreg -r -k AppleClamshellState -d 1`). If it cannot be read, the lid is
treated as open.

### A slow microphone

`event tap was disabled by the system — restarting it` right after a
`recording from ...` line means opening that device blocked the event-tap
callback long enough for macOS to kill the tap. An iPhone reached over
Continuity takes 3–6 seconds. While the tap is dead the key release is never
delivered, so hold-to-talk keeps recording until the next press and looks like
it has turned into a toggle.

Two things keep this from happening: the dictation start runs on its own
thread instead of the tap callback, and `DictationEngine::start` no longer
holds the `active` lock across the device open — everything else that reads it
(`is_active`, `stop`, `cancel`, `retarget`) is called from that same callback
and would queue behind it. A release, a grown combination or an Esc that lands
during the open is recorded and applied the moment the session goes live.

If a recording made this way comes back empty, the key really was released
before the microphone finished opening; there is no audio from before the
device was ready.

The sample rate is fixed when capture starts and never changes mid-utterance —
a replacement device is either opened at that rate or converted to it, because
changing rates halfway would make everything after the switch play back at the
wrong speed.

### The second microphone (Right ⌘)

Settings → Microphone → Second microphone names a device to record from
instead while Right ⌘ is held with a dictation hotkey, or pressed during a
dictation. The dictation still starts on the usual microphone. The second one
opens on a capture thread of its own and takes over once it is live, so the
usual one records whatever is said while an iPhone spends its 1–3 seconds
opening, and a phone that is out of reach (an open that hangs for tens of
seconds, then fails) costs nothing but the switch.

| Line | Means |
|---|---|
| `second microphone asked for — '<usual>' keeps recording while it opens` | Right ⌘ was seen; the open has started |
| `recording from '<name>' at <n> Hz` (a second time) | the second device is being opened |
| `second microphone '<name>' took over from '<usual>' after <n> ms` | the switch happened; the usual microphone is closed |
| `second microphone could not be used (<reason>) after <n> ms — staying on '<usual>'` | the dictation finished on the usual microphone; `it is not connected` means the device was not in the system's list at all |
| `second microphone finished opening after its dictation ended` | the key was released before the second microphone was ready; it is closed again straight away |
| `Right ⌘ during a dictation, but no second microphone is set` | the key works, nothing is chosen in Settings |

None of these lines appearing means Right ⌘ never reached Speakly: it needs
the Accessibility permission, and it is not a microphone key when a profile's
own hotkey uses Right ⌘ (Settings says so under the picker).

While listening, the pill names the microphone recording in small grey print,
updated if a disconnect moves the dictation onto another device. Once Right ⌘
asks for the second microphone that becomes a tag: grey while it opens, green
with its name once it records, and amber "… unavailable" when it could not be
used or dropped out mid-dictation.

## The recording indicator

The pill is placed in Cocoa screen coordinates: points, one origin for all
displays. It logs where it went:

```
pill → screen 0,0 1440x900, placed at 480,96 (cursor 582,383)
```

If it is ever invisible again, that line says which display was chosen and
whether the position is inside it. Two failure signatures to look for:

- `no NSScreen contains the pointer at x,y (N screens)` — AppKit could not
  match the cursor to a display, so placement fell back to Tauri's monitor API.
- `no monitor contains the cursor at x,y` — the fallback could not either, so
  the pill went to the primary display.

Neither should happen. They exist because the original bug was exactly this:
placement went through Tauri's `PhysicalPosition`, whose per-monitor rects are
each derived from that monitor's own scale factor. On a mixed-DPI setup those
rects neither tile nor agree with the physical cursor position, so
`monitor_from_point` silently matched nothing and a position computed for one
display could land the window off every screen.

### The pill stops appearing after the first dictation

Look for `pill → screen ...` in the log. If the line is there for a dictation
you saw nothing during, the pill was shown and something hid it again.

Every finished dictation arms a timer that returns the tray and pill to idle
after 0.9-4.5 seconds, and a finalize thread can emit `Idle` for a session
that has already ended. Neither is cancelled when a new dictation starts, so
a session begun inside that window — dictating twice in a row, which is
normal — used to have its pill hidden while it was still recording. The
recording and paste worked, so the only symptom was an invisible pill, and it
repeated for every dictation after the first.

Both signals are now ignored while a dictation is running, and the log says
so: `ignored a stale idle signal — a dictation is running`.

Each show writes two lines — where it went, and what AppKit makes of the
window afterwards:

```
pill → screen 0,0 1920x1080, placed at 720,96 (cursor 856,500)
pill state: visible=true occluded=false alpha=1.00 app-active=Some(false)
```

| What the log shows | What it means |
|---|---|
| no `pill → screen` line at all | `show` was never called — the dictation never reached the listening phase |
| `visible=false` | the window was not ordered in |
| `occluded=true` | AppKit does not consider the content visible, and WebKit is then free to stop drawing it: the window is placed and ordered in, but the pill never paints |
| `alpha=0.00` | the window is transparent |
| all three fine | it is genuinely on screen — compare the coordinates against the display you were looking at |

`pill state` is read about 400 ms after the pill is shown, not at the moment
of showing. AppKit updates occlusion asynchronously, and a read taken straight
after `show()` reports `occluded=true` for a pill that is plainly on screen and
painted — so treat that line from builds before this change with suspicion.

Three explanations for an invisible pill have been tested and ruled out by
measurement rather than argument:

- **Window ordering from a background app.** Reproduced directly against
  AppKit with an accessory-policy, non-activating, floating window, another app
  frontmost, over repeated hide/show cycles. It stays visible throughout.
  `app-active` is logged only as context.
- **The webview's content process dying.** Killing Speakly's WebKit content
  processes makes Tauri's default termination handler reload the page, and the
  UI comes back on its own.
- **WebKit suspending a view that has been hidden for about five minutes.** The
  real pill, driven through the production `AppSink` show/hide path, was hidden
  for 390 seconds and shown again. It painted and animated within two seconds,
  with `visible=true occluded=false alpha=1.00`.

None of these reproduced the report because none of the test machines had
**Stage Manager** on — and that was the cause. The affected Mac's log showed
`occluded=true` on nearly every dictation for days, and the exceptions were all
dictations into an app running full screen, a Space that Stage Manager does not
manage. With Stage Manager on, only the current stage's apps are composited.
Speakly is never the active app while you dictate, so its pill window was
ordered in but never drawn. The pill now carries the
`canJoinAllApplications` collection behavior (macOS 13+), which lets a floating
overlay join other apps' stages and full-screen Spaces. It is applied when the
window is built and again on every show.

The `pill state` line also reports `onscreen=`: whether the window is in the
WindowServer's on-screen list, which neither `isVisible` nor `occlusionState`
can tell you.

That field exposed a second failure, two days after the first fix. Stage
Manager was on, and Arc left full screen. macOS then moved the windows of
Arc's full-screen Space to the desktop Arc returned to, and the pill went with
them (it joins other apps' full-screen Spaces). After that the pill showed on
that one desktop only, with `onscreen=Some(false)` everywhere else. Asserting
its collection behavior again did not bring it back, and neither did ordering
it front again. The window itself was stuck, and a fresh one is not, so a
pill that is not on screen once it has settled is now rebuilt:

```
pill is not on screen (spaces=[6] active=5) — rebuilding its window
pill state after rebuild: visible=true occluded=false alpha=1.00 app-active=Some(false) onscreen=Some(true)
```

`spaces=` is every Space the WindowServer has the window in, and `active=` is
the Space you are on. A single Space that is not the active one means the pill
was pinned. The rebuilt window opens in the current dictation state, so it
shows the same thing the old one would have.

A pill is rebuilt at most once every 30 seconds. If the new window does not
reach the screen either, the log says `the rebuilt pill is not on screen
either (…)`, meaning a cause a fresh window cannot fix. A second failure
within the 30 seconds logs `rebuilt recently, not again`.

To check whether Stage Manager is on: `defaults read com.apple.WindowManager
GloballyEnabled` (`1` = on). The Dock logs each Space switch as `switching to
space N for window(…) ordered on non-visible space`, which is how you line up
the Space you were on with a `pill state` line. Read it with `/usr/bin/log
show --predicate 'process == "Dock"'` (in zsh, a bare `log` is a builtin).

## Permissions

| Line | Means |
|---|---|
| `hotkey registration: <name>: '<hotkey>' needs the Accessibility permission` | sided hotkeys are inert until granted |
| `modifier tap install failed (Accessibility missing?)` | the event tap could not install, so Esc-to-cancel and side-specific hotkeys are off |

Permission grants are keyed to the app's **designated requirement**, not to a
particular build. Since releases are signed with the Developer ID identity, the
requirement is hash-independent and grants survive updates:

```
identifier "com.speakly.app" and anchor apple generic
  and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */
  and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */
  and certificate leaf[subject.OU] = "3L92BZK46V"
```

Note it names the certificate, not a code hash — which is why a rebuild keeps
the grants.

Check a build with `codesign -d -r- /Applications/Speakly.app`. If that comes
back ad-hoc (`cdhash`-based), permissions will be re-asked on every update —
which is why `scripts/build-local.sh` refuses to build rather than fall back
to ad-hoc signing.

## Updates

`update available: <version>` at startup means the updater reached
`latest.json` and found something newer. Update archives are signed with a
minisign key whose public half is in `tauri.conf.json`; only the release
workflow holds the private half, so a locally built `.tar.gz` will not install
as an update (and the local build prints a key-mismatch warning saying so).

A found update installs itself unless that is switched off in Settings →
Updates. The sequence in the log is `update available: <v>` → `installed
update <v>` → `relaunching into <v>`. The relaunch waits for 20 seconds with
no dictation running, so it cannot land mid-sentence; if that quiet moment
never comes it logs `it will start on the next launch` and gives up, which is
harmless because installing has already replaced the bundle on disk.

Installing writes `relaunching <path>` and the app comes back on its own. It
does not use `tauri_plugin_process::relaunch`, which cannot work here: that
asks Tauri to exit and relies on Tauri re-spawning the binary *after* the
`RunEvent::Exit` callback returns, and ours never returns — it `_exit`s to
skip ggml's Metal destructors. The exit handler does the spawn itself.

**"Could not fetch a valid release JSON from the remote"** means
`/releases/latest/download/latest.json` did not come back as JSON. This used
to happen on every single release: semantic-release published the GitHub
release seconds after the push, and the build uploaded `latest.json` to it ten
minutes later, so for that whole window the latest release had no assets and
every running app's update check failed. The release is now held as a draft —
invisible to `/releases/latest` — until its assets are uploaded. If the error
comes back, check whether the newest release has assets:

```
gh release view --json tagName,isDraft,assets
```
