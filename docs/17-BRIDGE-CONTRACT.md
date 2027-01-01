# Bridge contract

How the Flutter frontend and the Rust engine talk. If this and the code disagree, fix one
of them in the same commit.

## The layering

```
flutter_ui/ (Dart)           widgets, layout, theme, input
    |  generated bindings
crates/lumit-bridge          the surface: calls in, readings and frames out
    |  plain Rust calls
engine crates                core, project, media, eval, gpu, audio, cache, render
```

The bridge is a leaf. No engine crate depends on it, and it depends on no frontend.

## The transport

`crates/lumit-bridge/src/api/**` declares everything Dart can call.
`flutter_rust_bridge_codegen` (pinned version, run from `flutter_ui/`) writes
`frb_generated.rs` and `flutter_ui/lib/src/rust/**`. Never hand-edit those. Run
`.\scripts\codegen.ps1` after any `api/**` change, then rebuild. A content hash in both
halves means a mismatched library refuses to start.

## The four rules

1. **No panic crosses.** The generated code wraps every call in `catch_unwind`. A panic
   still reaches Dart as a thrown exception, so every function returns
   `Result<_, BridgeError>` with a calm sentence, and a throw means a bug.
2. **The generator owns memory.** Nothing is hand-freed. Only frames cross as bulk data.
3. **One lock, held briefly.** Each project's state sits behind its own `RwLock`, held for
   one transition. The change observer is told after the lock drops.
4. **The library is required.** No placeholder mode. Flutter tests drive the real engine,
   so `cargo build -p lumit_bridge` comes first.

## Commands down, references up

- Dart never holds the document. It holds handles (`ProjectReference`,
  `CompositionReference`, `LayerReference`, `ItemReference`) and calls methods on them.
- A `ScopedChange` stream names which handle an edit touched, so only that part redraws.
- A completed action publishes one engine edit and produces one undo entry. A
  compound edit can stage several operations in a single batch.
- A drag previews changes against the revision on which it began. The worker
  receives a temporary document or an edit to apply to that revision. The
  operation commits on release. Cancelling leaves the document unchanged.
- The engine clamps parameter values to their declared range. The frontend's clamp is only
  it agreeing.
- The frontend holds interaction state (playhead, zoom, selection). The engine holds
  policy. If a Dart change needs a clock, a queue, a retry or a staleness flag, it belongs
  in Rust.
- Time crosses as exact `{num, den}` or frame indices, never float seconds. Use
  `time_of_frame` and `frame_at_time` rather than doing the maths in Dart.
- Layer keys use layer time. A clip effect uses the placement's clock and an
  authored element inside a clip uses its source clock. Use the same mapping
  for drawing a key, dragging it and committing its new time.
- Long calls report progress on their own stream.

### Editing a selection

A selection command names the composition and the selected placements or layers.
A command prepared against an earlier snapshot includes its revision.
Rust resolves the selection, checks locks and computes the change before publishing it. A successful
`BridgeSelectionOutcome` can carry the resulting revision, affected layer
ranges and the identities of copies and their members. Consume this information
against the matching revision. A stale or refused command must leave existing
selection and history intact.

A `PropertyEdit` stages writes to the selected owner. Its preview takes the
current staged snapshot and resets the draft to its starting point. Stage the
final values again on release and call `finish` once. An edit inside shared
artwork identifies the occurrence by its layer and clip. The preview isolates
that use temporarily. The committed edit includes any required copy and its
property changes together.

## Frames

- On Windows and Linux the desktop shell, Viewer and renderer share a Vulkan device.
  The Viewer receives an image handle. On macOS the runner uses an IOSurface.
- With the optional Linux DMA-BUF transport, the runner checks the graphics device
  before importing an NVIDIA frame. Importing it on another card can crash the driver.
- Small, bounded stills still cross as pixels: thumbnails, scope traces, the dropper's
  window. The engine caps their size.
- Scope traces, dropper reads, progress and frame timings ride the frame response stream.
  Timings only while the frontend asks for them.
- The Export comparison streams full-size decoded samples in frame order,
  with frame offsets relative to the start of the requested sample.
  Each preview is bounded to a short run. The Viewer drops stale frames and
  cancels the run when the source or settings change.

## Timeline media

Placements share the source index across workspaces. A trim, slip or Retime edit
changes the mapping from a screen column to source time. A relink or a change of
interpretation can change the index itself. Keep drawing coordinates local to the
visible range so adjacent columns stay distinct near the end of a long edit.

- `color_strip_info` gives the source key, interpreted rate and picture count.
  `color_strip_run` returns colours in time order and a flag for newly decoded
  pictures. A page holds 64 frames. A negative count asks for pages ending at
  the requested page. Zero reads up to 256 cached pages without starting a decoder.
  Only the forward analysis pass fills gaps. A wide column uses each covered
  frame in proportion to its overlap with the column.
- `waveform_page` addresses 131,072 samples at 48 kHz. Each cell summarises
  64 samples. Close views can read individual samples. A group of 32 cells
  supplies extrema and squared energy only when the query includes the whole group.
- `cached_waveform_run` can skip existing pages during background indexing.
  Request the same `multiwave` setting for every page, cached run and
  `open_waveform_source` query. Plain uses one plane per channel. Frequency
  uses three per channel in low, mid, high order. Display runs read at most
  256 plain or 85 frequency pages. Each page starts with its plane count
  (`u32`) and scale (`f32`), then plane-major min, max and RMS triples (`i16`),
  padded to a full page. Group and plane totals follow as min, max and
  squared energy triples (`f64`).
  Values are little-endian. Verify the page digest before using cached totals.
  `open_waveform_source` returns the inclusive range of contiguous, verified
  pages held by the handle. Other clips using the same recording, streams and
  frequency setting can use that handle within those bounds.
- `audio_mix_peaks` reads the prepared mix for the current edit. Zero peaks
  mean silence. An empty result means the mix is pending or the bus has gone.

## Display text

Effect labels, parameter names and keymap descriptions cross in British English beside a
stable id. The frontend translates them through `flutter_ui/lib/l10n/engine_labels.dart`,
so a new engine string needs an entry there. Don't build display strings with `format!`.
Send the pieces. Layer names, file paths and the like are the user's and pass through.

## Features

Rendering is always built. The bridge enables `media`, `desktop-vulkan` and
`shared-texture-macos` by default. A feature changes what a function does and
keeps the Dart API the same on every platform.

## Threads

Export runs on its own thread inside `lumit-bridge::export`. Long work runs on engine
threads, and the frontend polls or listens for progress.

The script folder and its contents are read asynchronously. Settings, File and the command
palette share the resulting list. Building a menu must never walk the file system.
