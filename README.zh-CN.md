<p align="right"><a href="./README.md">English</a> | <b>简体中文</b></p>

<p align="center">
  <a href="https://lumitlab.com">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="web/public/media/lumit-wordmark.svg">
      <img alt="Lumit" src="web/public/media/lumit-wordmark-dark.svg" width="300">
    </picture>
  </a>
</p>

<p align="center">
  <b>围绕你的工作流程打造的合成工具</b><br>
  由剪辑师打造，为剪辑师而生。
</p>

<p align="center">
  <a href="https://lumitlab.com/download">下载 Lumit</a> ·
  <a href="https://web.lumitlab.com">在浏览器中试用</a> ·
  <a href="https://docs.lumitlab.com">手册</a> ·
  <a href="https://lumitlab.com/projects">示例项目</a> ·
  <a href="https://lumitlab.com/releases">更新日志</a> ·
  <a href="https://discord.gg/dc3p3XC7mM">Discord</a>
</p>

<p align="center">
  <a href="https://github.com/luminalmvm/Lumit/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/luminalmvm/Lumit?sort=semver&label=release&style=flat-square&color=35785e"></a>
  <a href="https://github.com/luminalmvm/Lumit/releases"><img alt="下载量" src="https://img.shields.io/github/downloads/luminalmvm/Lumit/total?style=flat-square&color=35785e"></a>
  <a href="https://github.com/luminalmvm/Lumit/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/luminalmvm/Lumit/ci.yml?branch=main&label=CI&style=flat-square"></a>
  <a href="LICENSE"><img alt="许可证：GPLv3" src="https://img.shields.io/badge/licence-GPLv3-35785e?style=flat-square"></a>
</p>

Lumit 是一款适用于 Windows、macOS 和 Linux 的免费开源编辑器。在同一个项目里，你可以跟着节拍剪辑素材、制作文字动画，再把画面合成起来。无需注册账号，即可使用全部效果、导出格式和分辨率。

<p align="center">
  <img src="assets/readme/hero.gif" alt="正在剪辑中的 Lumit：查看器里播放着一束光的爆发，左侧是效果控件，右侧是效果和预设，下方是带有图层和关键帧的时间线" width="100%">
</p>

## 快速上手

- [安装 Lumit](https://lumitlab.com/download)，然后[创建你的第一个合成](https://docs.lumitlab.com/start/first-composition/)。
- **拆解 [Stella](https://lumitlab.com/projects#stella)**。这是 andrea68 在 SeterMD 作品的基础上制作的[官网](https://lumitlab.com)背景动画。下载项目，关闭 Mesh warp 效果，看看星光的拖尾有什么变化。
- [查看更新日志](https://lumitlab.com/releases)或[下载历史版本](https://github.com/luminalmvm/Lumit/releases)。

## 认识 Lumit

一个[序列图层](https://docs.lumitlab.com/use/sequence-layers/)就能把整段剪辑放在时间线的同一行里。每个片段都有独立的速度曲线，你可以放慢一个镜头来配合节拍，而不改变下一个剪辑点的位置。

在素材图层中，你可以用两种视图调整同一段[变速](https://docs.lumitlab.com/use/retime/)。先在数值图表里选定节拍落在哪一帧，再切换到速度图表，调整到达这一帧之前的速度变化。

<p align="center">
  <img src="assets/readme/lanes.gif" alt="Lumit 的时间线只显示多个图层中带关键帧的行，关键帧在轨道中被框选并移动" width="100%">
</p>

你可以选择适合当前任务的[工作区](https://docs.lumitlab.com/use/workspaces/)，也可以自由停靠面板并保存布局。剪辑、动画、调色和混音都可以在同一个合成中完成。

<table>
  <tr>
    <td width="50%"><img src="web/src/assets/shots/graph-workspace.png" alt="时间线中的图表编辑器：效果控件、查看器，以及在时间线中打开的属性曲线"></td>
    <td width="50%"><img src="assets/readme/nodes.gif" alt="节点工作区：横跨窗口的效果连线链，旁边是查看器"></td>
  </tr>
  <tr>
    <td><b>图表编辑器</b> · 调整曲线或关键帧之间的速度。</td>
    <td><b>节点</b> · 连接效果，在查看器中观察结果。</td>
  </tr>
  <tr>
    <td><img src="web/src/assets/shots/audio-workspace.png" alt="音频工作区：左侧是混音条，右侧是电平和节拍检测，时间线下方是波形"></td>
    <td><img src="web/src/assets/shots/cut-workspace.png" alt="剪切工作区：片段的效果和关键帧，查看器旁的源视图，以及带有声音的片段轨道"></td>
  </tr>
  <tr>
    <td><b>音频</b> · 混音并标记节拍。</td>
    <td><b>剪辑</b> · 修剪时对照源素材和剪辑后的画面。</td>
  </tr>
</table>

### 剪辑与合成

- **剪辑对白。** [编辑转录文本](https://docs.lumitlab.com/use/editing-by-transcript/)就能删掉一句话，或把它移到前面。你还可以在[多机位剪辑](https://docs.lumitlab.com/use/multicam/)中切换角度，并添加[字幕](https://docs.lumitlab.com/use/captions/)。
- **制作动画。** 让一个[形状](https://docs.lumitlab.com/use/shapes/)渐变成另一个，让文字逐词动起来，或让摄像机在 3D 图层之间穿行。
- **调整画面。** 组合使用 [200 多种内置效果](https://docs.lumitlab.com/effects/)，用 [Roto 画笔](https://docs.lumitlab.com/use/roto-brush/)分离主体，再到[调色工作区](https://docs.lumitlab.com/use/grading/)统一不同镜头的色调。
- **边做边预览。** Lumit 会缓存已渲染的帧，还可以[根据查看器的大小调整预览分辨率](https://docs.lumitlab.com/use/preview/)，不影响导出画质。操作日志和自动保存能帮助你在崩溃后恢复编辑内容。

### 与其他工具配合

你可以[导入 After Effects 项目](https://docs.lumitlab.com/tutorials/after-effects-import/)，也可以在 Windows 和 macOS 上[关联 DaVinci Resolve 时间线](https://docs.lumitlab.com/use/resolve-link/)。Lumit 支持 [OFX 效果](https://docs.lumitlab.com/use/plugins/)和 [CLAP、VST3 音频插件](https://docs.lumitlab.com/use/audio-plugins/)。

使用 [JavaScript](https://docs.lumitlab.com/use/scripts/)、[命令行或 MCP](https://docs.lumitlab.com/use/command-line/) 自动执行重复操作。

## 协作编辑

[多人编辑](https://docs.lumitlab.com/use/projects/#shared-projects)支持包括主持人在内的最多 16 人同时编辑同一个项目。每个人都有自己的指针、播放头和选区。在本地网络或自己的服务器上共享项目是免费的。

<p align="center">
  <img src="assets/readme/shared.gif" alt="共享项目：查看器里显示着另外两个人带名字的指针，时间线上是他们各自颜色的播放头" width="100%">
</p>

[Lumit Pro](https://lumitlab.com/pro) 提供项目托管、带时间点评论的预览链接、在线备份、设置同步和远程导出。共享托管项目时，只有主持人需要订阅 Pro。

## 参与社区

Lumit 目前处于公开测试阶段。欢迎[提交问题](https://github.com/luminalmvm/Lumit/issues/new)、[加入 Discord](https://discord.gg/dc3p3XC7mM) 或[赞助开发](https://github.com/sponsors/luminalmvm)。

贡献代码前，请先阅读[贡献指南](docs/GUIDE.md)和[术语表](docs/01-GLOSSARY.md)。修复问题请向 `main` 提交 PR，新功能请向 `nightly` 提交 PR。合并前必须通过 CI。

### 翻译

请在[翻译页面](https://lumitlab.com/translate)选择语言，通过 GitHub issue 提交修改。仓库内只直接编辑英文源字符串。

<p>
  <a href="https://lumitlab.com/translate"><img alt="简体中文" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fzh.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="繁體中文" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fzh_Hant.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="西班牙语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fes.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="德语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fde.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="法语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Ffr.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="巴西葡萄牙语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fpt.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="意大利语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fit.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="波兰语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fpl.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="乌克兰语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fuk.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="阿拉伯语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Far.json&style=flat-square"></a>
  <a href="https://lumitlab.com/translate"><img alt="哈萨克语" src="https://img.shields.io/endpoint?url=https%3A%2F%2Flumitlab.com%2Fbadges%2Fkk.json&style=flat-square"></a>
</p>

## 从源码构建

引擎使用 Rust 和 wgpu，位于 `crates/`。界面使用 Flutter，位于 `flutter_ui/`，两者在 `crates/lumit-bridge` 连接。

需要 Rust 稳定版（由 `rust-toolchain.toml` 固定），用于媒体处理的 **FFmpeg 8.x 或 9.x**，以及用于绑定生成器的 **LLVM 18**。头文件、链接库和运行库应来自同一套 FFmpeg 构建。较新的 LLVM 会静默生成有问题的绑定，因此 Windows 和 Linux 都固定在 18。

<details>
<summary><b>Windows</b></summary>

在 `%USERPROFILE%\ffmpeg\` 下解压一个 [BtbN FFmpeg shared/GPL build](https://github.com/BtbN/FFmpeg-Builds/releases)，然后运行：

```powershell
winget install LLVM.LLVM --version 18.1.8
. .\scripts\win-dev-env.ps1 -Persist
cargo test --workspace
```
</details>

<details>
<summary><b>macOS</b></summary>

如果要与 macOS 发布构建保持一致，请在构建和测试时指定 FFmpeg 8：

```sh
brew install ffmpeg@8
export FFMPEG_PKG_CONFIG_PATH="$(brew --prefix ffmpeg@8)/lib/pkgconfig"
export PATH="$(brew --prefix ffmpeg@8)/bin:$PATH"   # 测试用 ffmpeg 命令行生成媒体文件
cargo test --workspace
```

Xcode 自带的 libclang 在这里可以直接使用，不需要另外安装 LLVM。
</details>

<details>
<summary><b>Linux</b></summary>

Ubuntu 26.04 自带 FFmpeg 8，所以只需要安装软件包：

```sh
sudo apt install pkg-config libclang-18-dev libasound2-dev libgl-dev libegl-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libx11-dev libxcursor-dev libxi-dev \
  libxrandr-dev libxcb1-dev libwayland-dev \
  libavcodec-dev libavformat-dev libavutil-dev libswscale-dev libswresample-dev \
  libavfilter-dev libavdevice-dev
```

如果发行版自带的 FFmpeg 版本较旧（例如 Debian 13），可以解压一个 [BtbN FFmpeg shared/GPL build](https://github.com/BtbN/FFmpeg-Builds/releases)：

```sh
# Arch / Artix: sudo pacman -S pkgconf clang18 llvm18
mkdir -p ~/ffmpeg8
# 和 CI 使用的是同一个带日期的构建，并用同一个哈希校验
f=ffmpeg-n8.1.2-50-g1a748fe2cd-linux64-gpl-shared-8.1.tar.xz
curl -fsSLO https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-08-31-13-27/$f
echo "35dc428bf78d3f8a4447a68707338ecf9560ebcc7459967974f9ff5b1f84be24  $f" | sha256sum -c -
tar -xJf $f -C ~/ffmpeg8 --strip-components=1
# .pc 文件里写的是构建它的那台机器上的 prefix
sed -i "s|^prefix=.*|prefix=$HOME/ffmpeg8|" ~/ffmpeg8/lib/pkgconfig/*.pc
export PKG_CONFIG_PATH="$HOME/ffmpeg8/lib/pkgconfig:$PKG_CONFIG_PATH"
export LD_LIBRARY_PATH="$HOME/ffmpeg8/lib:$LD_LIBRARY_PATH"
export PATH="$HOME/ffmpeg8/bin:$PATH"
```

然后在构建所用的 shell 里把构建指向 LLVM 18，因为这些发行版默认的 `clang` 都更新：

```sh
export LIBCLANG_PATH=/usr/lib/llvm-18/lib          # Arch: /usr/lib/llvm18/lib
cargo test --workspace
```
</details>

从仓库根目录开始，使用对应平台的 Flutter 设备名（`windows`、`macos` 或 `linux`）启动编辑器。

```sh
cd flutter_ui
flutter run -d windows
```

## 仓库结构

- [docs/GUIDE.md](docs/GUIDE.md) 是入门的地方：如何构建和运行、代码必须遵守的规则，以及每个 crate 的作用。
- [docs/](docs/) 包含术语表、架构、性能与工程规则，以及桥接约定。
- [crates/](crates/) 是引擎，一个 Cargo 工作区，[flutter_ui/](flutter_ui/) 是界面。
- [web/](web/) 和 [web-docs/](web-docs/) 是 [lumitlab.com](https://lumitlab.com) 和[手册](https://docs.lumitlab.com)，不依赖仓库中的其他任何内容。

## 许可证

[GPLv3](LICENSE)。
