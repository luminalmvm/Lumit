---
title: Troubleshooting
description: Common problems.
sidebar:
  order: 3
---

## The app will not start

Lumit requires a GPU for rendering. You need a GPU that supports D3D12, Vulkan, or
Metal.

When Lumit cannot finish starting, it opens a window headed **Lumit could not start**. The
window gives the reason and the path of `lumit-diagnostics.log`, the file the same line
was written to. Both can be selected and copied.

## Part of the window reads "This part could not be drawn"

A panel, row or control that fails to draw is replaced by a box with that heading, the
first line of the fault, and the file it was recorded in. **Copy details** puts the fault
and the file's path on the clipboard. A box one row high shows the heading and the fault
only. The rest of the window carries on.

## Windows shows "Windows protected your PC"

The build is not code-signed on Windows, so SmartScreen warns on first run. Choose
**More info → Run anyway**. See [Installation](/start/install/).

## Media shows as missing

The project stores a reference to the file's path. If that file is moved or deleted, 
Lumit will be unable to find it and the asset reports it as missing.

To fix this, click the Relink button, and this allows you to locate the file to 
recover it. See [Importing media](/use/importing/).

## The Viewer says the preview cannot be shown

On a Linux laptop with two graphics cards, the Viewer shows a message in place of the
picture when Lumit is rendering on the NVIDIA card and its window is drawn by the other
one.

- Switch the machine to NVIDIA Performance mode.
- Start Lumit with PRIME render offload.

## The Flatpak cannot open footage on a drive

The Flatpak reads the home folder and anything mounted under `/media`, `/run/media` and
`/mnt`. A folder anywhere else has to be granted. See
[Installation](/start/install/#linux).

## Importing video freezes the computer

On Windows or Linux, turn off **Settings ▸ Preview and cache ▸ Hardware video decoding**
and open the project again.

## There is no sound

**Settings ▸ Audio** names the output device. While a device chosen there is not
connected, Lumit plays through the system default and says so under the row. On a machine
with nothing to play through, the row reads **This machine has no audio output.**

## Playback is slow, or quality drops while working

Under load, or while scrubbing values to try and provide realtime previews, Lumit 
may reduce quality. For smoother playback, lower the preview resolution and let the
cache fill on a first pass. See [Preview and playback](/use/preview/).

Lumit is a compositor. If you have chosen to render every frame, Lumit will do so as
efficiently as possible; unfortunately you will be limited by your own hardware, but
where possible increase cache sizes to let Lumit reduce the need to render. Despite 
previews not always being realtime or taking time to render, Lumit aims to provide a
responsive interface regardless of what's rendering.

## "Memory budget exceeded"

The frame the Viewer asked for needs more video memory than Lumit may use. Outside
playback, the Viewer draws it at the largest of a half to an eighth that fits three
quarters of the budget and the room other memory leaves. Where one fits the budget and
none fits the room, it is drawn at an eighth. Where an eighth is too big for three
quarters of the budget or is refused too, and during playback, the frame is not drawn,
the Viewer keeps the last picture and this window opens. It gives both sizes.

Where an edit or a redo of your own stopped frames that had been drawing, the window's
button is **Undo**, which undoes it. Otherwise, as after an undo or someone else's edit in a
shared project, the button is **Close**. During playback, playback stops. While frames
still do not draw, further edits do not open the window again.

The need is counted from the composition's size at the preview resolution, with more for
each adjustment layer and each layer with motion blur, for the heaviest Precomp, and for
the neighbouring frames an effect holds at once. What Lumit may use is the **Graphics
memory** budget under **Settings ▸ Preview and cache ▸ Resource governor**.

The Viewer draws the frame with a card that reports no memory figure. An export draws it
too. See [Exporting](/use/export/#the-queue).

While an export runs, the window does not open. The Viewer keeps the last picture and
tries again smaller.

## Does exporting look the same as what I see in the Viewer?

It may not. Exporting allows you to change certain options, including resolution and 
frame rate. Despite this, export will always render at full quality. Any adjustments 
you've made to the Viewer, such as changing the preview resolution, exposure, displayed
grids, etc. are not seen by the export. See [Exporting](/use/export/).

## "Could not check for updates"

The update check got no answer it could use. Where GitHub refused the request, the
message names its answer instead, such as **GitHub answered 403**: GitHub answers 403 when
its hourly limit for the address is used up. The line under **Edit ▸ Settings ▸ General ▸
Updates ▸ This version** keeps the last reason. See [Installation](/start/install/).

## A plugin is missing

When the start-up scan turns a plugin away, Lumit writes the reason to `plugin-scan.txt`
in its data folder. See [The scan report](/use/plugins/#the-scan-report).

A plugin in a folder Lumit does not scan is not in the report. See
[Add another folder](/use/plugins/#add-another-folder).

## Disk space drops while plugins are in use

Each OpenFX plugin bundle that renders keeps a frame file of about 512 MB,
`lumit-ofx-*.ring`, in the system temp folder. A bundle that is installed but not used
takes a few kilobytes. The files are deleted when Lumit closes.

## "Extensions need Microsoft WebView2, which isn't installed."

On Windows, extension panels need the Microsoft WebView2 runtime. **Get WebView2** opens
Microsoft's download page. See [Extensions](/use/extensions/).

## "This project is already open in another Lumit window"

A project is open in one Lumit window at a time. Opening it again brings that window
forward. Where the system does not allow that, this message shows instead, and the
project already loaded stays.

## Related

- [Installation](/start/install/)
- [Settings](/use/settings/)
- [Preview and playback](/use/preview/)
- [Exporting](/use/export/)
- [Plugins](/use/plugins/)
- [Extensions](/use/extensions/)
