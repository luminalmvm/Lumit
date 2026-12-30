# Working on Lumit

Lumit is a Windows-first motion-graphics and compositing editor. The engine is Rust on
wgpu, the interface is Flutter, and the two meet at one crate, `lumit-bridge`. GPLv3.

The other docs here:

| Doc | What it holds |
|---|---|
| [01-GLOSSARY.md](01-GLOSSARY.md) | What things are called. Binding on code, UI text and commits |
| [Editing across workspaces](cut-editing-design.md#what-owns-an-edit) | How sources, placements and layers share editing commands across NLE, Layers, Nodes and Audio |
| [05-ARCHITECTURE.md](05-ARCHITECTURE.md) | Threads, snapshots, how a frame is worked out, the GPU |
| [13-PERFORMANCE-RULES.md](13-PERFORMANCE-RULES.md) | Budgets, the resource governor, the degradation ladder |
| [14-ENGINEERING-RULES.md](14-ENGINEERING-RULES.md) | The rules every line of code follows |
| [17-BRIDGE-CONTRACT.md](17-BRIDGE-CONTRACT.md) | How the frontend and the engine talk |
| [DESIGN.md](../DESIGN.md) | The two styles, design rules and shared components |

The user manual is docs.lumitlab.com, built from `web-docs/`.

## 1. Build and run

Before the first Cargo build, run `python3 scripts/prepare-crates.py` from the repository root. It verifies the published crates and applies Lumit's Vulkan and FFmpeg patches. Use `--offline` with populated Cargo registry caches.

| Tool | Version | Why |
|---|---|---|
| Rust | pinned by `rust-toolchain.toml` | rustup reads the file, you don't pick one |
| FFmpeg | 9.1 on Windows and Linux, 8 on macOS | the Rust bindings are generated from the headers of the linked SDK |
| LLVM | 18 | The binding generator reads FFmpeg's headers through libclang. Newer ones emit blank structures |
| Flutter | see `scripts/desktop-runtime.json` | On Windows you also need Visual Studio's C++ desktop workload |

### Windows

1. Follow [Windows build setup](../README.md#building-from-source) for the paired media SDK and LLVM 18. Install Rust with `winget install Rustlang.Rustup`.
2. From the repository root, run `. .\scripts\win-dev-env.ps1`. The leading dot sets the environment for this shell. Use `-Persist` to keep it in new shells.
3. Get the [debug Vulkan shell](../flutter_ui/native/vulkan/README.md#build-the-desktop-package) once with `python flutter_ui/native/vulkan/desktop_shell.py build --mode debug`, which downloads it. Run `.\scripts\check.ps1`, then `cd flutter_ui` and `flutter run -d windows`.

For Windows validation use the Vulkan SDK 1.4.363.1 or later. In 1.4.357.0 the
validation layer can crash when the thread that loaded it exits before the next
test creates a texture. To test with a separate SDK, set `VK_LAYER_PATH` in the
test shell to the folder containing its validation layer manifest and DLL.

On a fresh checkout Flutter creates plug-in links for both Windows and Linux.
If Flutter reports that building with plug-ins requires symlink support, check
that your account can create symbolic links. Windows Developer Mode allows
Flutter to create them without running the editor as administrator.

### macOS

1. `brew install ffmpeg@8`. Homebrew's plain `ffmpeg` is 9.x. On an Intel Mac there's no
   prebuilt one, so Homebrew builds it from source.
2. In the shell you build from, since `ffmpeg@8` isn't linked into `PATH`:
   `export FFMPEG_PKG_CONFIG_PATH="$(brew --prefix ffmpeg@8)/lib/pkgconfig"` and
   `export PATH="$(brew --prefix ffmpeg@8)/bin:$PATH"`.
3. `cargo test --workspace`, then `cd flutter_ui; flutter run -d macos`.

Xcode's own libclang works, so there's no LLVM to install. The app icon needs Xcode 26
or newer. A release build needs `FLUTTER_XCODE_ARCHS="$(uname -m)"`, as Flutter otherwise
builds both architectures and Homebrew only has FFmpeg for yours.

Homebrew's `ffmpeg@8` is built without Snappy, which HAP export needs, so its test skips and
an app built this way can't write HAP. CI and the releases build their own FFmpeg with it, in
`.github/actions/ffmpeg8-macos`.

### Linux

Follow the [Linux setup](../README.md#building-from-source) for the paired media SDK,
development libraries and environment. Use LLVM 18 (`clang18 llvm18` on Arch).
Build a [Vulkan shell](../flutter_ui/native/vulkan/README.md#build-the-desktop-package)
for each Flutter mode you use. `flutter run` uses debug by default.

### Commands

From the repo root:

```
cargo test --workspace                      # every engine test
cargo test -p lumit-core some_test_name     # one test
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo build -p lumit_bridge                 # the library the Flutter tests load
.\scripts\check.ps1                         # CI's Rust checks, in CI's order
.\scripts\check.ps1 -Crate lumit-core       # workspace lint, one crate's tests
scripts/check.sh                            # on a Mac or Linux: workspace lint, changed crates' tests
scripts/check.sh lumit-core                 # or these crates, or --all
```

`scripts/check.ps1` and `flutter test` keep test playback out of your speakers.
For other local playback tests, set `LUMIT_TEST_SILENT_OUTPUT=1` on the test process only.
The mix, meters, playback clock and exported sound still run as usual.

From `flutter_ui/`:

```
flutter run -d windows                      # add --release to judge speed
flutter test test/theme_test.dart           # one file at a time, never the whole suite
flutter analyze
```

- The crate folder is `crates/lumit-bridge`, the package is `lumit_bridge`. Cargo wants the
  package name.
- `flutter run` builds the Rust side itself. A Rust change needs `q` and a fresh run.
- The dev profile optimises (`opt-level` 1, deps 2, hot crates 3), so a
  debugger steps unevenly. Use the tests. It also keeps line numbers only. To see variables
  in a debugger, set `CARGO_PROFILE_DEV_DEBUG=full` before you build.

### Short test runs and disk space

Reuse a warm build in the same checkout. For a cold build, the `quick` profile
keeps debug assertions and skips optimisation, debug symbols and incremental data.
Use it for focused correctness tests. Use the normal profiles for final checks,
timing, playback, GPU budgets and the Flutter bridge.

```powershell
.\scripts\quick-test.ps1 -Crate lumit-keymap
.\scripts\quick-test.ps1 -Crate lumit-keymap -Filter after_effects -Reuse
.\scripts\quick-test.ps1 -Crate lumit-gpu -Test all -Filter wgsl_validates
.\scripts\with-temp-target.ps1 { .\scripts\check.ps1 }
```

By default the Windows helper runs library tests and removes its temporary Cargo
output and test profile even on failure. `-Test` selects an integration test.
`-Reuse` keeps `target/quick` for repeated edits. On any platform use
`cargo test --profile quick -p lumit-keymap --lib` for the same reusable build.
When finished, if you own that build and it is idle, run
`cargo clean --profile quick --target-dir target` from this checkout.

The last example runs the full checks with disposable output. Allow space for the
whole build. Keep anything you need outside the temporary directory. Never share
a target directory between checkouts or run a blanket clean on a shared machine.

## 2. Making a change

1. Keep the diff to what the change needs.
2. Only add a test when it's essential, such as one that guards lost work, a crash, or
   wrong pixels. When behaviour changes, update the test that covers it rather than
   adding another.
3. `.\scripts\check.ps1` before a commit, or `scripts/check.sh --all` on a Mac or Linux.
4. If the change breaks a rule in these docs, change the doc in the same commit.
5. If the change adds or alters something a user can do, see or set, update the manual in
   `web-docs/` in the same pull request. The manual covers every feature. One that's hard
   to work out from its page also gets a walkthrough under `tutorials/`.
6. Don't add comments. `python scripts/comments.py check` holds every file to its count in
   `scripts/comment-baseline.json`. After deleting some, `python scripts/comments.py baseline`
   lowers it.

### Testing notes

- After changing an effect's declaration, run
  `cargo test -p lumit-core regenerate_fx_reference -- --ignored` and commit the updated
  `fx-reference.json`.
- After changing a script command, run
  `cargo test -p lumit-script regenerate_scripting_reference -- --ignored` and commit the
  manual's `reference/scripting.md`.
- `lumit-gpu` and `lumit-render` build their tests as one program each, since a program per file
  costs CI a link and a start-up every time. A new file goes in `tests/all/` with a `mod` line in
  its `main.rs`.
- `crates/lumit-gpu/tests/all/wgsl_validates.rs` checks every shader compiles. The CPU-oracle
  tests check they're right, and those need a GPU.
- GPU tests share one device per process and run one at a time. No adapter means a skip,
  unless `LUMIT_REQUIRE_GPU=1`.
- `WGPU_POWER_PREF=low` puts the engine on a two-card machine's integrated card, to time
  it the way a laptop without a graphics card runs it.
- Close every project you open, in tests too. Each holds a render worker and a GPU
  connection.
- The frb tests in `flutter_ui/test/frb/` load `target/debug/lumit_bridge.dll`. Build it
  first, with FFmpeg on `PATH`. A stale library shows up as "found 0 widgets".
- Nothing personal or machine-specific in a committed file. The repo is public.

### CI

`.github/workflows/ci.yml` runs on every pull request and push to `main` or `nightly`. A red CI blocks
everything else. Bug fixes go to `main`, which merges itself into `nightly`. New features go to
`nightly`, which merges into `main` for the next minor release.

`scripts/ci/plan.py` picks the jobs. Each job lists the files it reads, and runs only when a pull
request changes one of them. A job that has already passed on the same files is skipped, so merging a
tested pull request doesn't test it twice. `python scripts/ci/plan.py --explain HEAD` prints what the
last commit would run. A new job, or a test that reads a file somewhere new, goes in that script.

A job shown as skipped had nothing to do. A change to `web-docs/` alone skips CI.

| Runs on | Job | Checks |
|---|---|---|
| Every pull request and push | `plan` | fmt, comment lines, colours outside the theme, panics in `lumit-bridge/src/api` |
| | `linux` | the engine's tests, GPU tests on lavapipe with `LUMIT_REQUIRE_GPU=1` |
| | `linux-render` | the GPU and render tests in the crates' `all` programs |
| | `checks` | clippy `-D warnings`, the bridge without media, a release and a browser compile |
| | `dart` | analyze, and the Flutter tests that need no engine |
| | `frb` | the Flutter tests that load the engine |
| | `app-linux` | the Flutter tests that open a project, an extension's page on a real window, a release build |
| | `codegen` | regenerates the bridge and fails on any diff |
| Files with `cfg` code for that system | `windows-lint`, `macos-lint` | clippy on Windows and on a Mac |
| Pushes to `main` and `nightly` | `windows` | clippy, and the same tests as `linux` |
| | `windows-render` | the same tests as `linux-render` |
| | `macos` | the engine's tests, and the app with an extension's page |
| | `web` | the browser build, which `main` deploys |
| Once a day, and releases | `performance` | `lumit-bench` against the runner's baseline, fails at 1.6x worse |
| | `coverage` | engine line coverage, `--fail-under-lines 80`, only ever rises |
| | `ui-budget` | interface timings, recorded only |
| | `no-media` | the bridge's tests without media |
| | `ofx`, `ofx-fuzz` | the OFX host against real plugins, and under ASan |
| | `deps` | licences, advisories, sources |

A pull request that touches what a later job is about, such as `Cargo.lock` for `deps` or a change in or
beside `cfg(windows)` code for `windows`, runs it early.

When the checks after a merge or the daily ones fail, `report` opens an issue that names the jobs and the
pull requests merged since they last passed. It closes the issue when they pass again. A job that GitHub
finds no machine for, a Mac most often, is started again by `ci-retry.yml`.

The daily run repeats the pull request jobs even if they passed. That finds tests that only fail
sometimes, and saves the build caches when merges have skipped the jobs that save them.

To run a tier by hand: `gh workflow run ci.yml --ref <branch> -f tier=merge`, or `full`.

## 3. Strings, design and the frontend

### Strings

- Every user-facing string lives in `flutter_ui/lib/l10n/app_en.arb` with an `@key`
  description, and is read as `l10n.key`. Never inline.
- A string the engine sends (effect labels, keymap actions) also needs an entry in
  `flutter_ui/lib/l10n/engine_labels.dart`. `engine_labels_test.dart` fails without it.
- Never hand-edit the other `app_*.arb` files. `scripts/translations.ps1` writes them from
  the translation page on lumitlab.com.

### Design

The interface rules and shared components are in [DESIGN.md](../DESIGN.md).

### The frontend

Flutter is a view. It displays values and forwards calls. When something has to be
decided, Rust decides it. Read [17-BRIDGE-CONTRACT.md](17-BRIDGE-CONTRACT.md) before
touching either side.

After editing `crates/lumit-bridge/src/api/**`, run `.\scripts\codegen.ps1`. The generated
`frb_generated.rs` and `flutter_ui/lib/src/rust/**` are never hand-edited.

| `flutter_ui/lib/` | What it is |
|---|---|
| `shell/` | Menu bar, tool bar, dock, top line marks, notices, dialogues, settings, command palette |
| `panels/` | One file per panel: Viewer, Timeline, Graph editor, effect controls, project, scopes, audio |
| `state/` | App state and Dart-side caches. Also profiles, and the account and what it asks Lumit's server for |
| `widgets/` | Shared controls |
| `theme/` | The only place a colour is spelled out |
| `l10n/` | Strings and translations |
| `icons/` | Lumit's icon set, generated from `tool/icons/glyphs.json` |
| `src/rust/` | Generated bindings |

A file ending `_frb` calls the bridge.

On macOS two things arrive differently from Windows and Linux:

- A double-clicked `.lum` and a clicked `lumit://` invite link come as events, not
  arguments, and go to the Lumit already running if there is one. `OpenRequests` in
  `flutter_ui/macos/Runner/AppDelegate.swift` keeps them, and Dart takes them with
  `takeOpenRequests` in `state/app_state.dart` and reads them as arguments.
- The menus are the system's, and the whole tree is handed over at once. It's read when
  the document, the selection or the shell state changes and kept, so a rebuild asks the
  engine nothing. The in-window bar reads one menu as it opens.

## 4. The map

One Cargo workspace. Every `crates/lumit-*` folder is a member, one job each.

| Crate | Does |
|---|---|
| `lumit-core` | Rational time, the document, ops and undo, the snapshot store, expressions, the effect declarations |
| `lumit-project` | The `.lum` file and the footage packed into it, the op journal, autosave, crash recovery |
| `lumit-eval` | Frame keys, epochs, the worker thread count, the scheduler core |
| `lumit-render` | The pixel pass: decode worker, draw lists, compositor, effect dispatch, cache tiers, export, the headless renderer |
| `lumit-gpu` | The one wgpu device, the WGSL kernels, the compositor, colour, readback |
| `lumit-cache` | The frame cache: RAM and disk tiers with byte budgets |
| `lumit-budget` | The resource governor's ledger |
| `lumit-flow` | Optical flow, CPU and WGSL |
| `lumit-media` | FFmpeg: probe, index, seek, hardware decode, encode. Reads PSD and Illustrator files by layer |
| `lumit-media-broker` | The process an Illustrator file is read in, held to 4 GiB and a deadline, so a bad one can't take Lumit down |
| `lumit-tether` | Starts a broker with no window and ends it, and anything it started, when Lumit does. Holds it to a memory cap where one is asked for |
| `lumit-audio` | Playback, the audio clock, mixing, waveforms, beat detection |
| `lumit-text` | Text: system fonts, shaping, layout and rasterisation |
| `lumit-colour` | OCIO, implemented natively |
| `lumit-track` | Tracking and the camera solve |
| `lumit-roto` | The roto brush's maths |
| `lumit-ml` | Installed addons: model packs and the model runtime |
| `lumit-import` | After Effects import |
| `lumit-lottie` | Vector export: Lottie, dotLottie and animated SVG, the check of what won't come across, and Lottie, SVG and EPS import |
| `lumit-keymap` | Shortcuts |
| `lumit-surface` | Control surfaces: Tangent panels through Tangent's Hub, and MIDI controllers through MIDI learn |
| `lumit-script` | Commands: the named edits scripts, the command line and MCP make, all through one `dispatch`, the JavaScript script runner with After Effects' scripting objects (`ae.js`), and the live endpoint other programs drive the open Lumit through (`live.rs`) |
| `lumit-cli` | The command line's launcher, `lumit-cli`: loads the bridge library from beside it and runs the command line in it. Ships beside the bridge, in `lib\` on Windows |
| `lumit-scene` | A 3D model read from a file (glTF, FBX, OBJ, STL, PLY, DAE, Alembic, USD, or anything else the user's Blender turns into glTF) as plain data |
| `lumit-ingress` | Limits for reading untrusted input |
| `lumit-peer` | Authenticating the plugin broker pipes and the live endpoint |
| `lumit-share` | Shared projects: the host's end, a guest's end, the encrypted channel between them, a member's end of a project kept online (`online.rs`), and the link a remote export's files cross (`remote.rs`). Lumit's own relay and its server are each dialled through a door the interface keeps (`state/relay_door.dart`, `state/online_door.dart`) |
| `lumit-relay` | The relay a shared project can meet at, and what both ends say to one. Also a program, `lumit-relay`, with nothing but std in it |
| `lumit-extensions` | Installed extensions: reading an `extension.json` and the LFX effects it lists, `.lfx` packages, and the folders they live in |
| `lumit-fx-macros` | `#[derive(Effect)]` |
| `lumit-ofx`, `-ofx-broker`, `-ofx-testplug` | The OFX host, the process a plugin runs in, test plugins |
| `lumit-aplug`, `-aplug-broker`, `-aplug-testplug` | The same for CLAP and VST3 audio plugins |
| `lumit-bench` | The performance harness CI runs |
| `lumit-bridge` | The seam Flutter calls. Also carries the command line (`cli.rs`), which exports a comp, runs a script on a project and answers MCP on one (`lumit-script`'s `mcp.rs`), with no window. Package name `lumit_bridge` |

Built-in effects live in `crates/lumit-core/src/fx/effects/`.

Dependencies point down only: bridge, then engine crates, then `lumit-core`. No engine
crate knows a UI exists. `lumit-core` has no GPU, codec or audio dependency.

| Outside `crates/` | What it is |
|---|---|
| `flutter_ui/` | The app |
| `web/`, `web-docs/` | lumitlab.com and docs.lumitlab.com (Astro). Nothing depends on them |
| `scripts/` | `build`, `check`, `codegen`, `translations`, `manual-pages`, `shots`, `sign-release`, `win-dev-env`. Each answers `-?` |
| `packaging/` | Windows installer, macOS dmg, Linux desktop files, Flatpak |
| `tools/` | The After Effects export script and its audit kit |
| `.github/workflows/` | `ci.yml`, and `release.yml` on a `v*` tag and nightly from `nightly`, which leaves a draft that `scripts/sign-release.ps1` signs and publishes |
