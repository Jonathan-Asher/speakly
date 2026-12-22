# [2.12.0](https://github.com/Jonathan-Asher/speakly/compare/v2.11.0...v2.12.0) (2026-12-22)


### Features

* show in the pill which microphone is recording ([1e87610](https://github.com/Jonathan-Asher/speakly/commit/1e87610598f4b0598393ba5b5ede2ee6e697821f))

# [2.11.0](https://github.com/Jonathan-Asher/speakly/compare/v2.10.1...v2.11.0) (2026-12-03)


### Features

* record from a second microphone while Right ⌘ is held ([ed54ea0](https://github.com/Jonathan-Asher/speakly/commit/ed54ea03034179a49aa96583af355ff264e0e9d5))

## [2.10.1](https://github.com/Jonathan-Asher/speakly/compare/v2.10.0...v2.10.1) (2026-09-30)


### Bug Fixes

* rebuild the recording pill when macOS pins it to one Space ([693cec7](https://github.com/Jonathan-Asher/speakly/commit/693cec793abfa124d2837a3eafa78502e2d23ddd))

# [2.10.0](https://github.com/Jonathan-Asher/speakly/compare/v2.9.1...v2.10.0) (2026-09-27)


### Bug Fixes

* show the recording pill when Stage Manager is on ([730c632](https://github.com/Jonathan-Asher/speakly/commit/730c632947b932be5ae983222dfe1c270facd4e4))
* skip the MacBook's own microphone while the lid is closed ([afe9caf](https://github.com/Jonathan-Asher/speakly/commit/afe9caf02d7cce679e195a2180bf4fb2179abdcd))


### Features

* add your own instructions to a profile's cleanup and translation ([dd3e579](https://github.com/Jonathan-Asher/speakly/commit/dd3e5795d6a082a0034c678bfbbd00fa015fa770))

## [2.9.1](https://github.com/Jonathan-Asher/speakly/compare/v2.9.0...v2.9.1) (2026-09-15)


### Bug Fixes

* read the pill's window state after it settles, not at the moment of showing ([58cf6e1](https://github.com/Jonathan-Asher/speakly/commit/58cf6e18cd6979709a7bdfe54f2dad8709955c66))

# [2.9.0](https://github.com/Jonathan-Asher/speakly/compare/v2.8.10...v2.9.0) (2026-09-14)


### Features

* install updates without being asked ([6e8717c](https://github.com/Jonathan-Asher/speakly/commit/6e8717ce860d1ea1cc93d318a36538892e423957))

## [2.8.10](https://github.com/Jonathan-Asher/speakly/compare/v2.8.9...v2.8.10) (2026-09-14)


### Bug Fixes

* log what AppKit makes of the pill's window on every show ([0f9f649](https://github.com/Jonathan-Asher/speakly/commit/0f9f6492be62e990221485606aa8e757241fe74d))

## [2.8.9](https://github.com/Jonathan-Asher/speakly/compare/v2.8.8...v2.8.9) (2026-09-14)


### Bug Fixes

* say in the log whether the pill actually landed on screen ([c3af9ed](https://github.com/Jonathan-Asher/speakly/commit/c3af9ed60a24c5b012ff7f3a4bd1d95cb7cbb9de))

## [2.8.8](https://github.com/Jonathan-Asher/speakly/compare/v2.8.7...v2.8.8) (2026-09-14)


### Bug Fixes

* stop a finished dictation hiding the next one's pill ([c4877c2](https://github.com/Jonathan-Asher/speakly/commit/c4877c295a83122980858fae7840413986b426c7))

## [2.8.7](https://github.com/Jonathan-Asher/speakly/compare/v2.8.6...v2.8.7) (2026-09-11)


### Bug Fixes

* don't let a slow microphone turn hold-to-talk into a toggle ([849d94e](https://github.com/Jonathan-Asher/speakly/commit/849d94e59e5c68aceaf048581d0e3c71f021168d))

## [2.8.6](https://github.com/Jonathan-Asher/speakly/compare/v2.8.5...v2.8.6) (2026-09-10)


### Bug Fixes

* stop publishing a release before its assets exist ([546dde6](https://github.com/Jonathan-Asher/speakly/commit/546dde6c93dd88b7be682507c7702e1d565cc0d7))

## [2.8.5](https://github.com/Jonathan-Asher/speakly/compare/v2.8.4...v2.8.5) (2026-09-10)


### Bug Fixes

* actually relaunch after an update, and copy either version from history ([22a2fed](https://github.com/Jonathan-Asher/speakly/commit/22a2fed24fd65975c260b54d9bd08112f5efdaf5))

## [2.8.4](https://github.com/Jonathan-Asher/speakly/compare/v2.8.3...v2.8.4) (2026-09-10)


### Bug Fixes

* let the capture thread exit when its service is dropped ([519d69e](https://github.com/Jonathan-Asher/speakly/commit/519d69ee0e1a9359332d07e1a3ef5a60cce303f7))

## [2.8.3](https://github.com/Jonathan-Asher/speakly/compare/v2.8.2...v2.8.3) (2026-09-10)


### Bug Fixes

* keep the microphone list live, and show the fallback chain end to end ([324bedb](https://github.com/Jonathan-Asher/speakly/commit/324bedb4f1ad81204e3e20adc10606c05eaa7573))

## [2.8.2](https://github.com/Jonathan-Asher/speakly/compare/v2.8.1...v2.8.2) (2026-09-10)


### Bug Fixes

* keep the recording pill on screen, and give microphones a priority order ([4e3b175](https://github.com/Jonathan-Asher/speakly/commit/4e3b175d3a19cd026124f1a431380210355673b1))

## [2.8.1](https://github.com/Jonathan-Asher/speakly/compare/v2.8.0...v2.8.1) (2026-09-10)


### Bug Fixes

* swallow Escape when it cancels a dictation ([e900faf](https://github.com/Jonathan-Asher/speakly/commit/e900faf74d9dc29ddfe0afd8b29ee90cedac1acb))

# [2.8.0](https://github.com/Jonathan-Asher/speakly/compare/v2.7.3...v2.8.0) (2026-09-10)


### Features

* choose which microphone to record from ([cce7841](https://github.com/Jonathan-Asher/speakly/commit/cce784165ec650278bda5eb92a166d9c5667c48f))

## [2.7.3](https://github.com/Jonathan-Asher/speakly/compare/v2.7.2...v2.7.3) (2026-09-10)


### Bug Fixes

* transcribe the whole recording in one pass, not chunk by chunk ([884175c](https://github.com/Jonathan-Asher/speakly/commit/884175c8c14a02f37efbff8f2fd0460503f1a8d8))

## [2.7.2](https://github.com/Jonathan-Asher/speakly/compare/v2.7.1...v2.7.2) (2026-09-09)


### Bug Fixes

* never discard audio whose chunk decoded to nothing ([fa4807e](https://github.com/Jonathan-Asher/speakly/commit/fa4807e021f51d512a6c97c64df9fc935bcd2dbc))

## [2.7.1](https://github.com/Jonathan-Asher/speakly/compare/v2.7.0...v2.7.1) (2026-09-09)


### Bug Fixes

* retargeting a dictation re-transcribes the whole utterance ([e49e587](https://github.com/Jonathan-Asher/speakly/commit/e49e58724f69d1b9545681bca711f1be4d1ae671))

# [2.7.0](https://github.com/Jonathan-Asher/speakly/compare/v2.6.0...v2.7.0) (2026-09-08)


### Features

* window lifecycle and end-on-key-release ([6e9d379](https://github.com/Jonathan-Asher/speakly/commit/6e9d379fabeac85ee6766019f1af2a9dbdec4c2f))

# [2.6.0](https://github.com/Jonathan-Asher/speakly/compare/v2.5.0...v2.6.0) (2026-09-08)


### Bug Fixes

* don't let a growing combination trigger other apps' hotkeys ([1e6390c](https://github.com/Jonathan-Asher/speakly/commit/1e6390cb60f14711dc48b7734566d69c73726b75))
* make Esc-to-cancel actually reachable, and visible when it fires ([86ec944](https://github.com/Jonathan-Asher/speakly/commit/86ec944411dbef15ec061c93f7028f5204284003))


### Features

* **hotkeys:** side-specific modifier combinations ([cda372a](https://github.com/Jonathan-Asher/speakly/commit/cda372ae9cace8e752eac123b592dd51474e1da2))

# [2.5.0](https://github.com/Jonathan-Asher/speakly/compare/v2.4.1...v2.5.0) (2026-08-26)


### Features

* Refine — clean up dictated speech before pasting ([9304c12](https://github.com/Jonathan-Asher/speakly/commit/9304c12611509a42309a7507306d988dcc5325c0))

## [2.4.1](https://github.com/Jonathan-Asher/speakly/compare/v2.4.0...v2.4.1) (2026-08-26)


### Bug Fixes

* never touch UI from the emitting thread (root cause of the freezes) ([773bae2](https://github.com/Jonathan-Asher/speakly/commit/773bae2fa93a68d74e578424c713584f9902d591))

# [2.4.0](https://github.com/Jonathan-Asher/speakly/compare/v2.3.2...v2.4.0) (2026-08-26)


### Features

* actionable user-facing error messages ([13e7ad0](https://github.com/Jonathan-Asher/speakly/commit/13e7ad0fffd8b5df7e14c7fb2507a55aaef71228))

## [2.3.2](https://github.com/Jonathan-Asher/speakly/compare/v2.3.1...v2.3.2) (2026-08-26)


### Bug Fixes

* **translate:** current Groq default model, actionable Google 403 ([2c563f2](https://github.com/Jonathan-Asher/speakly/commit/2c563f25c98aa406442700a3b43dc355a7953cb8))

## [2.3.1](https://github.com/Jonathan-Asher/speakly/compare/v2.3.0...v2.3.1) (2026-08-26)


### Bug Fixes

* hotkey recorder suspends dictation hotkeys while capturing ([1403adf](https://github.com/Jonathan-Asher/speakly/commit/1403adfb7b6da416b2c3a5709b810f97d4ff94d2))

# [2.3.0](https://github.com/Jonathan-Asher/speakly/compare/v2.2.0...v2.3.0) (2026-08-26)


### Features

* unified input dispatcher — combination evolution, safe Esc, no plugin re-entrancy ([0835606](https://github.com/Jonathan-Asher/speakly/commit/08356061d8368cf2baea6e18047fa6ed63f64468))

# [2.2.0](https://github.com/Jonathan-Asher/speakly/compare/v2.1.0...v2.2.0) (2026-08-26)


### Features

* instant toggle start on key-down, Esc cancels recording ([62e05c1](https://github.com/Jonathan-Asher/speakly/commit/62e05c12299af1e49b84e86fcb87fb0b588b52e9))

# [2.1.0](https://github.com/Jonathan-Asher/speakly/compare/v2.0.1...v2.1.0) (2026-08-25)


### Features

* toggle mode for bare-modifier hotkeys ([89f124c](https://github.com/Jonathan-Asher/speakly/commit/89f124cf184f4a585bf8101175eae22f057b691c))

## [2.0.1](https://github.com/Jonathan-Asher/speakly/compare/v2.0.0...v2.0.1) (2026-08-25)


### Bug Fixes

* toggle-mode hotkeys and onboarding relapse after profile edits ([97751e8](https://github.com/Jonathan-Asher/speakly/commit/97751e8e0a547fe73b7cc16a8a656262db8053e5))

## [1.0.2](https://github.com/Jonathan-Asher/speakly/compare/v1.0.1...v1.0.2) (2026-08-25)


### Bug Fixes

* main-thread deadlock on dictation start ([f811515](https://github.com/Jonathan-Asher/speakly/commit/f811515698641e8847df19dc5c79a920e7664640))

## [1.0.1](https://github.com/Jonathan-Asher/speakly/compare/v1.0.0...v1.0.1) (2026-08-25)


### Bug Fixes

* mic permission prompt reliability + local signed builds ([1e55d0d](https://github.com/Jonathan-Asher/speakly/commit/1e55d0dd361eb1b964cdd16d6100f76e434abad8))

# 1.0.0 (2026-08-25)


### Bug Fixes

* **ci:** stage the meeting sidecar before cargo steps (externalBin validation) ([89dfb98](https://github.com/Jonathan-Asher/speakly/commit/89dfb98d3e47343782446927198e37d31b172fb3))
* clean residue gate — managed model paths only, exclude workflows from grep ([0561cf2](https://github.com/Jonathan-Asher/speakly/commit/0561cf2d9bd88389bf7593070702ed45bee450ab))
* **diarize:** statically link sherpa-onnx/onnxruntime — bundled app crashed on missing dylib ([c76a886](https://github.com/Jonathan-Asher/speakly/commit/c76a886ebed55ab0abc802186022e73b03be1783))
* dictation-release crash and abort-on-quit ([c4fc23d](https://github.com/Jonathan-Asher/speakly/commit/c4fc23dbf4dfeb244d4f46e9e94d391313ea6f7c))
* **models:** hidden flag on diarization registry entries post-merge ([81957fc](https://github.com/Jonathan-Asher/speakly/commit/81957fc2dfa2edcca1822b9aeb9c730bfc739212))


### Features

* **diarize:** speaker identification — sherpa-onnx pipeline, merge, files+meetings, rename UI ([d790fca](https://github.com/Jonathan-Asher/speakly/commit/d790fca338b70dc46417cfb941dfee5918a69a59))
* **engine:** streaming dictation — live partials, Silero VAD gate, silence trim ([3dc9683](https://github.com/Jonathan-Asher/speakly/commit/3dc9683f998d9b08b737a77cf873a3dbe951e97b))
* **files:** file transcription — symphonia decode, prioritized job queue, exports, Files view ([123ff44](https://github.com/Jonathan-Asher/speakly/commit/123ff44afa48c9abf3b24f6d21a6bdf4f1430edb))
* **meetings:** system-audio capture via ScreenCaptureKit sidecar with live transcript ([a2c8442](https://github.com/Jonathan-Asher/speakly/commit/a2c84422261f5642d9cfeddeac75beac0860f723))
* **models:** model manager — registry, resumable downloads, Models UI ([a57ef30](https://github.com/Jonathan-Asher/speakly/commit/a57ef304f0160ca220d03c743809dd4b8382da68))
* onboarding wizard, Settings section, permissions plumbing, retention purge ([cafdba4](https://github.com/Jonathan-Asher/speakly/commit/cafdba46977ed6b3dc63426082e7c2e3cb80fb9c))
* P1 dictation vertical slice — hold-to-talk, warm decode, paste, HUD, tray ([676bfd2](https://github.com/Jonathan-Asher/speakly/commit/676bfd2aea3e99577174229b0d53e76f731a56d7))
* polish pack — docx/pdf exports, history segments+filters, non-activating HUD, modifier-hold hotkeys ([c66f42d](https://github.com/Jonathan-Asher/speakly/commit/c66f42d5b222d27ada43816c2a840c72d890520c))
* **profiles:** profile CRUD + hotkey recorder + tray popover ([2f836aa](https://github.com/Jonathan-Asher/speakly/commit/2f836aace36433827e97195bdc01ae8a5a989d3d))
* **release:** auto-updater, signed release pipeline, diagnostics, acknowledgements ([faecfdc](https://github.com/Jonathan-Asher/speakly/commit/faecfdc764ebd0cfae52127edc476c1752ba1579))
* Speakly 2.0 foundation — Tauri 2 workspace, Rust STT engine, P0 spikes ([f0128ae](https://github.com/Jonathan-Asher/speakly/commit/f0128ae1d15b8892d4d1d1e429d87c9b417cd90c))
* SQLite transcript history — FTS5 Hebrew search, dictation persistence, History view ([48bf8e8](https://github.com/Jonathan-Asher/speakly/commit/48bf8e86e0d0b2b86534a46416569217a9fc1b38))
* translation stage + Keychain — the He→En dictation flow ([0dc4851](https://github.com/Jonathan-Asher/speakly/commit/0dc4851b71daa01c082edb7f743faecccfdc06c5))
