<p align="right"><b>English</b> | <a href="./README.zh-CN.md">简体中文</a></p>

<p align="center">
  <a href="https://lumitlab.com">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="web/public/media/lumit-wordmark.svg">
      <img alt="Lumit" src="web/public/media/lumit-wordmark-dark.svg" width="300">
    </picture>
  </a>
</p>

<p align="center">
  <b>Compositing, built around your workflow</b><br>
  Built by editors, for editors.
</p>

<p align="center">
  <a href="https://lumitlab.com/download">Download Lumit</a> ·
  <a href="https://web.lumitlab.com">Try in browser</a> ·
  <a href="https://docs.lumitlab.com">Manual</a> ·
  <a href="https://lumitlab.com/projects">Example projects</a> ·
  <a href="https://lumitlab.com/releases">Release notes</a> ·
  <a href="https://discord.gg/dc3p3XC7mM">Discord</a>
</p>

<p align="center">
  <a href="https://github.com/luminalmvm/Lumit/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/luminalmvm/Lumit?sort=semver&label=release&style=flat-square&color=35785e"></a>
  <a href="https://github.com/luminalmvm/Lumit/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/luminalmvm/Lumit/total?style=flat-square&color=35785e"></a>
  <a href="https://github.com/luminalmvm/Lumit/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/luminalmvm/Lumit/ci.yml?branch=main&label=CI&style=flat-square"></a>
  <a href="LICENSE"><img alt="Licence: GPLv3" src="https://img.shields.io/badge/licence-GPLv3-35785e?style=flat-square"></a>
</p>

Lumit is a free, open-source editor for Windows, macOS and Linux. Cut footage to a beat, animate text and composite the shot in the same project. You can use every effect, export format and resolution without an account.

<p align="center">
  <img src="assets/readme/hero.gif" alt="Lumit mid-edit: a burst of light playing in the Viewer, effect controls at the left, effects and presets at the right, and a Timeline of layers and keyframes below" width="100%">
</p>

## Get started

- [Install Lumit](https://lumitlab.com/download) and [make your first composition](https://docs.lumitlab.com/start/first-composition/).
- **Explore [Stella](https://lumitlab.com/projects#stella)** by andrea68, based on work by SeterMD. Download the project behind the [website](https://lumitlab.com) and switch off Mesh warp to see how it shapes the star’s trail.
- [Read the release notes](https://lumitlab.com/releases) or [download a previous build](https://github.com/luminalmvm/Lumit/releases).

## Inside Lumit

A [Sequence layer](https://docs.lumitlab.com/use/sequence-layers/) holds a whole edit on one row of the Timeline. Each clip has its own speed curve. You can slow down a shot to land on a beat without moving the next cut.

On a Footage layer, [Retime](https://docs.lumitlab.com/use/retime/) gives you two views of the same edit. Use Value to choose which frame lands on the beat, then switch to Speed to shape the ramp into it.

<p align="center">
  <img src="assets/readme/lanes.gif" alt="Lumit's Timeline showing only the keyframed rows of several layers, with keyframes boxed and moved in the lanes" width="100%">
</p>

Choose a [workspace](https://docs.lumitlab.com/use/workspaces/) for the job, or dock the panels where you want them and save the layout. You can keep the same composition open as you move from cutting to animation, colour and sound.

<table>
  <tr>
    <td width="50%"><img src="web/src/assets/shots/graph-workspace.png" alt="A property curve in the graph editor beneath the Viewer"></td>
    <td width="50%"><img src="assets/readme/nodes.gif" alt="The Nodes workspace: a wired effect chain across the window, the Viewer beside it"></td>
  </tr>
  <tr>
    <td><b>Graph editor</b> · Shape a curve or adjust the speed between keyframes.</td>
    <td><b>Nodes</b> · Connect effects and see the result in the Viewer.</td>
  </tr>
  <tr>
    <td><img src="web/src/assets/shots/audio-workspace.png" alt="The Audio workspace: mixer strips at the left, levels and beat detection at the right, a waveform under the Timeline"></td>
    <td><img src="web/src/assets/shots/cut-workspace.png" alt="The NLE workspace: a clip's effects with their keyframes, a source view beside the Viewer, and tracks of clips with their sound under them"></td>
  </tr>
  <tr>
    <td><b>Audio</b> · Mix sound and mark the beats.</td>
    <td><b>NLE</b> · Compare the source with your edit as you trim.</td>
  </tr>
</table>

### Editing and compositing

- **Cut dialogue.** [Edit the transcript](https://docs.lumitlab.com/use/editing-by-transcript/) to remove a sentence or move it earlier. Switch angles in a [multicam edit](https://docs.lumitlab.com/use/multicam/) and add [captions](https://docs.lumitlab.com/use/captions/).
- **Animate a shot.** Morph one [shape](https://docs.lumitlab.com/use/shapes/) into another, animate text a word at a time or move a camera through 3D layers.
- **Build a look.** Combine [over 200 built-in effects](https://docs.lumitlab.com/effects/), isolate a subject with [Roto brush](https://docs.lumitlab.com/use/roto-brush/) and match shots in the [Colour workspace](https://docs.lumitlab.com/use/grading/).
- **Preview as you work.** Lumit caches finished frames and can [match preview resolution to the Viewer](https://docs.lumitlab.com/use/preview/) without changing the exported picture. A journal and autosaves help recover edits after a crash.

### Working with other tools

You can [import After Effects projects](https://docs.lumitlab.com/tutorials/after-effects-import/). On Windows and macOS, you can also [link a DaVinci Resolve timeline](https://docs.lumitlab.com/use/resolve-link/). Lumit supports [OFX effects](https://docs.lumitlab.com/use/plugins/) and [CLAP and VST3 audio plugins](https://docs.lumitlab.com/use/audio-plugins/).

Automate repeated edits with [JavaScript](https://docs.lumitlab.com/use/scripts/), the [command line or MCP](https://docs.lumitlab.com/use/command-line/).

## Work together

[Multi-edit](https://docs.lumitlab.com/use/projects/#shared-projects) lets up to 16 people, including the host, edit a project together. Each person has their own pointer, playhead and selection. Sharing on your network or through your own server is free.

<p align="center">
  <img src="assets/readme/shared.gif" alt="A shared project: two other people's pointers named in the Viewer, and their playheads in their own colours on the Timeline" width="100%">
</p>

[Lumit Pro](https://lumitlab.com/pro) adds hosted projects, preview links with timed comments, online backups, settings sync and remote export. Only the host needs Pro to share a hosted project.

## Get involved

Lumit is in public beta. [Report a bug](https://github.com/luminalmvm/Lumit/issues/new), [join the Discord](https://discord.gg/dc3p3XC7mM) or [sponsor development](https://github.com/sponsors/luminalmvm).

For code changes, start with the [contributor guide](docs/GUIDE.md) and [glossary](docs/01-GLOSSARY.md). Send fixes to `main` and new features to `nightly`. CI must pass before merging.

### Translations

Choose a language on the [translation page](https://lumitlab.com/translate) and submit your changes through a GitHub issue. Only the English source strings are edited directly in this repository.

<p>
  <a href="https://lumitlab.com/translate"><img alt="Chinese, Simplified" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fzh.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Chinese, Traditional" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fzh_Hant.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Spanish" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fes.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="German" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fde.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="French" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Ffr.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Portuguese, Brazilian" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fpt.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Italian" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fit.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Polish" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fpl.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Ukrainian" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fuk.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Arabic" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Far.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="Kazakh" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fkk.json&style=flat-square"></a>
</p>

## Building from source

Before the first Cargo build, run `python3 scripts/prepare-crates.py` from the repository root. It verifies the published crates and applies Lumit's Vulkan and FFmpeg patches. Use `--offline` with populated Cargo registry caches.

The engine is Rust and wgpu, in `crates/`. The interface is Flutter, in `flutter_ui/`, and the two meet at `crates/lumit-bridge`.

Rust is pinned by `rust-toolchain.toml`. Windows and Linux x64 use LLVM 18 and
the Vulkan-enabled FFmpeg 9.1 SDK in [desktop-runtime.json](scripts/desktop-runtime.json).
The [Vulkan desktop instructions](flutter_ui/native/vulkan/README.md) cover the
matching Flutter shell. Use the same SDK for headers, linking and packaging.

<details>
<summary><b>Windows</b></summary>

`install` downloads FFmpeg and Lumit's own build of its video libraries. If it says
one is missing, your revision changes how they are built. Then run
`wsl python3 scripts/desktop-media.py build --target windows` with Docker first, or
extract CI's `desktop-video-windows` artifact for the revision into `.lumit-deps/video`.

```powershell
python scripts/desktop-media.py install
winget install LLVM.LLVM --version 18.1.8
. .\scripts\win-dev-env.ps1
cargo test --workspace
```
</details>

<details>
<summary><b>macOS</b></summary>

To match the macOS release build, point the build and test commands at the FFmpeg 8 keg:

```sh
brew install ffmpeg@8
export FFMPEG_PKG_CONFIG_PATH="$(brew --prefix ffmpeg@8)/lib/pkgconfig"
export PATH="$(brew --prefix ffmpeg@8)/bin:$PATH"   # the tests make their media with the ffmpeg CLI
cargo test --workspace
```

Xcode's own libclang works here, so there's no LLVM to install. Homebrew's FFmpeg 8 is built
without Snappy, so a Lumit built this way can't export HAP. The releases can.
</details>

<details>
<summary><b>Linux</b></summary>

For Debian and Ubuntu, install the development packages below. The build step
downloads Lumit's own build of FFmpeg's video libraries, or makes it with Docker when
your revision changes how they are built. Use the exports in each new shell.

```sh
sudo apt install pkg-config libclang-18-dev libasound2-dev libgl-dev libegl-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libx11-dev libxcursor-dev libxi-dev \
  libxrandr-dev libxcb1-dev libwayland-dev curl git
python3 scripts/desktop-media.py build --target linux
python3 scripts/desktop-media.py install
export FFMPEG_ROOT="$(python3 scripts/desktop-media.py locate)"
export FFMPEG_LINK_MODE=dynamic FFMPEG_LIBS_DIR="$FFMPEG_ROOT/lib" FFMPEG_INCLUDE_DIR="$FFMPEG_ROOT/include"
export LD_LIBRARY_PATH="$FFMPEG_ROOT/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$FFMPEG_ROOT/bin:$PATH" LIBCLANG_PATH=/usr/lib/llvm-18/lib
cargo test --workspace
```
</details>

From the repository root, start the editor with the Flutter device name for your platform (`windows`, `macos` or `linux`).

```sh
cd flutter_ui
flutter run -d windows
```

## The repository

- [docs/GUIDE.md](docs/GUIDE.md) is the place to start. How to build and run it, the rules code has to follow, and what each crate does.
- [docs/](docs/) has the glossary, architecture, performance and engineering rules, and the bridge contract.
- [crates/](crates/) is the engine, a Cargo workspace, and [flutter_ui/](flutter_ui/) is the interface.
- [web/](web/) and [web-docs/](web-docs/) are [lumitlab.com](https://lumitlab.com) and the [manual](https://docs.lumitlab.com), and depend on nothing else here.

## Licence

[GPLv3](LICENSE).
