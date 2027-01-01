# Vulkan desktop build

The desktop shell, viewer and Rust renderer share one Vulkan device. A decoded
video picture can stay on that device through colour conversion, compositing
and presentation. The shell uses the normal Flutter platform runner for input,
plugins and window management. It presents to a Win32 surface or a GTK child
surface on X11 or Wayland.

On Linux a frame starts one screen refresh after the last. The rate is read
from the screens Lumit's windows are on four times a second, and the slowest
one is used, since every frame draws every window.

Each Flutter surface creates its drawing and resource contexts with one
thread-safe Vulkan memory allocator. A snapshot made on the raster thread
can be freed by the IO thread through the resource context. Both contexts
must use the same allocator even when they already share a device and queue.
After the final IO drain, the cleanup queue drops its context reference
before the surface abandons the contexts.

The viewer borrows the final display texture, including frames served from
the GPU cache. Flutter releases it after drawing. A scope or cache backup
that reads the same image during that lease samples a private snapshot so
the displayed image can remain in its shader-readable Vulkan layout.

A device that is lost, as a driver reset loses it, takes Flutter's drawing with
it. The runner says so and starts Lumit again on the open project, and the edits
in its journal are offered back. Without a working Vulkan device the runner says
that Vulkan is needed and closes. A window is blended with what is behind it only
while a see-through style is on, and stays solid on a card that can't blend one.

The shell keeps the device alive while the editor is open. FFmpeg retains
each decoded image and its semaphore through the last GPU read. When the
adapter has only one queue the renderer and shell serialise submissions
with the same device lock. Closing a Viewer retires its handle immediately.
An image already submitted to Skia stays leased until the GPU finishes.
Skia samples the encoded display bytes through a UNORM view, including
when the compositor wrote them through an sRGB attachment.

The NLE preview keeps active footage, ordinary effects and overlays on the GPU
as resources permit. Each layer can fall back to CPU-readable frames
independently. Up to four idle decoders are kept for nearby cuts. At reduced
preview sizes the conversion shader filters the source pixels into the requested
image size, preserving the layer's original dimensions for timeline transforms.
Strip analysis reduces each supported picture on the GPU and reads back a
small colour grid. Effects that need CPU pixels can use the same decoder.
FFmpeg selects a Vulkan-capable decoder for the stream, including compute
decoders for formats such as ProRes. Other pixel layouts use GPU decoding with
readback when the driver and decoder support them. Unsupported profiles use
software decoding.

Single-file H.264 and HEVC exports can pass an uncropped, composition-size
8-bit RGB render directly to Vulkan Video with the default sRGB/Rec.709
setting. The writer converts to NV12 and copies into a profile-compatible
encoder image on the GPU. It checks the device and encoder before opening
the output, and uses the regular encoder selection if the check fails.

On Windows the Resolve plug-in imports editor-owned Vulkan buffer memory into
the CUDA or OpenCL queue supplied by Resolve. A CPU host request still receives
ordinary pixels. Extension panels use a windowed WebView2 controller with
ANGLE's Vulkan backend. WebView2 owns presentation of the browser window.

## Build the desktop package

1. Install the Vulkan SDK, Ninja, Git and the native build toolchain. On Linux
   install the Flutter engine's GTK 3, X11, Xext and Wayland development dependencies.
2. Run `python flutter_ui/native/vulkan/desktop_shell.py build --mode release`.
   It downloads the shell from [lumit-flutter](https://github.com/luminalmvm/lumit-flutter)
   when one is published for these sources (`scripts/desktop-prebuilt.json`).
   Otherwise it syncs the pinned Flutter checkout, applies Lumit's changes and
   builds one, which takes over an hour. Either is cached for the selected build
   mode. Use `--checkout PATH` for an already synced engine. Debug and profile
   builds need their own matching shell.
3. Follow the [desktop media setup](../../../README.md#building-from-source).
   `scripts/desktop-media.py` downloads libraries from
   [lumit-ffmpeg](https://github.com/luminalmvm/lumit-ffmpeg) in the same way, or
   applies the video format patch to the matching FFmpeg sources and builds
   libavutil and libavcodec in the pinned FFmpeg-Builds toolchain, against the
   NVIDIA headers older drivers still answer to. To build, use Linux or WSL with Docker, or extract CI's `desktop-video-windows` or `desktop-video-linux` artifact into
   `.lumit-deps/video` for the same revision. Run `install` on the target system.
   It verifies the SDK archive, library version, patch and hardware contexts.
   `--offline` uses previously downloaded archives and a local build image.
   The patch restricts image usages to what the device supports for each
   decode or encode profile.
4. Build the bridge with `cargo build --release --locked -p lumit_bridge --features desktop-vulkan`
   using the Vulkan SDK, `glslc`, and the matching FFmpeg headers and libraries.
   Run `flutter build windows --release` or `flutter build linux --release` in
   `flutter_ui`. CMake installs the cached Vulkan shell and checks its viewer API.
   Set `LUMIT_VULKAN_FLUTTER_ENGINE` to select an explicit matching shell and
   `LUMIT_PREBUILT_BRIDGE` to reuse an already built bridge. Bundle the same
   FFmpeg runtime used to build the bridge. Run
   `python scripts/desktop-media.py verify --bundle <directory>` on the result.
   Use the directory containing the executable. On Linux unset `LD_LIBRARY_PATH`
   for this check.

## Verify the handoffs

- Set `LUMIT_VULKAN_TEST_MEDIA` to an 8-bit or Main 10 HEVC source and
  `LUMIT_VULKAN_TEST_INDEX` to a writable index cache directory. Run the
  ignored `exact_gpu_frames_agree_with_software_after_seeking` test in
  `lumit-media`, then `decode_on_compositor_device` and
  `cut_renders_resident_video_after_a_seek` in `lumit-render`.
  For each, use `cargo test --release -p <crate> --features desktop-vulkan --lib <name> -- --ignored`.
- With a 60 fps source longer than two minutes, run `benchmark_vod_scrubbing`
  in `lumit-render` using the same variables. It measures the time to a
  GPU-ready frame in microseconds. Window composition and display refresh
  happen after that measurement.
- After a driver update or on a new card, run
  `every_clip_reads_as_it_does_on_the_processor` in `lumit-render`. It encodes
  about 40 short H.264, HEVC, AV1, VP9 and ProRes clips, then compares every
  frame and 30 jumps in each with software decoding. `LUMIT_CLIPS` names a
  folder that keeps the clips for the next run, `LUMIT_CLIP` picks clips by
  part of their name, and `WGPU_POWER_PREF` as `low` or `high` picks the card.
- To check another codec, point `LUMIT_VULKAN_TEST_MEDIA` at a clip in that
  format and run `vulkan_readback_after_seeking` in `lumit-render`. It
  requires actual hardware frames and compares the first frame and a seek
  against software decoding, including alpha. On an unsupported camera
  profile, run `unsupported_vulkan_profile_uses_software` with that clip.
- Run `rendered_vulkan_frames_round_trip_through_export` in `lumit-render`
  with `VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation` on a device with
  H.264 High and HEVC Main encode support. It exports both codecs, checks
  every frame used the GPU handoff, and decodes each file to verify its pixels.
- The CMake project under `tests` presents Flutter frames to a real window,
  creates and releases GPU snapshots during resize, and checks for continued
  presentation and clean shutdown. Configure it with a JIT
  `FLUTTER_EMBEDDER_DIR`, `FLUTTER_ICU_DATA`, and `FLUTTER_TEST_ASSETS`
  containing the compiled kernel for `tests/animate.dart`. Run `ctest -V`.
  Linux can run this on X11 and Wayland separately.
- For a desktop application smoke test, set `LUMIT_VULKAN_TRACE` to a writable
  file. Open a project with visible video. The events `windowPresent` and
  `viewerPresent` identify the first window presentation and the first one
  containing a sampled viewer image. Enable the Vulkan validation layer to
  check the image lifetimes and queue synchronization through shutdown.
- On Windows, pause an isolated test project on a frame with visible detail.
  Decode that same frame independently to a PNG. With `windows-capture`,
  `opencv-python` and `pywin32` installed in the test environment, run
  `python tests/visible_preview.py <editor-pid> <reference.png>` from this
  directory. The test checks the actual window pixels against the reference.
  Supply `--region LEFT TOP RIGHT BOTTOM` for a custom viewer layout.
- To test Windows extension panels, build a separate release bundle with
  `--target=native/vulkan/tests/extension_panel.dart`. Set `LUMIT_PANEL_TEST_DIR`
  to an empty writable directory and start the bundle. The fixture records
  the WebGL renderer, checks extension messaging and verifies the captured
  panel pixels in `result.txt`.
- On Windows, build the OFX CMake project with `LUMIT_TEST_GPU_DELIVERY=ON`.
  Point `LUMIT_RESOLVE_INTEROP_TEST` at `lumit_vulkan_delivery_test.exe` and
  run `cargo test -p lumit-render --features desktop-vulkan --lib resolve_imports_vulkan_pixels_in_another_process -- --ignored`.

### Measuring a desktop session

Set `LUMIT_FRAME_TRACE` to a new file before starting the editor. Play a
section, stop and scrub. Close the editor and run
`python scripts/frame-profile.py <file> --fps 60` from the repository root.
Use the composition frame rate for the hitch threshold. The trace is opt-in
and contains timings, counters and transient numeric IDs. It omits paths and
project names. Repeat with tracing off to check for measurement overhead.

A presentation means the window system accepted a swap containing the
Viewer image. This measures the application through the compositor submission
and cannot report when the monitor displayed it. Repainting an old image
does not count twice. The interval calculation excludes pauses between runs
and shuttle speeds above one. The first picture after a seek can be a
temporary image. The requested picture is timed separately. Frames prepared
ahead of a stop may never be shown. The report counts published playback
images without a presentation separately. It flags when the same Viewer
instead showed a requested still at the same frame number, as can happen
on stopping. This checks the frame number and does not compare pixels.
When the playback worker notices a new document revision, the report times
the first accepted picture prepared from that point. Repeated edits can
supersede each other. The measurement starts when the worker notices the
edit, so it excludes input latency. Discard any run reporting lost events.

Cache transfers report the size of the uncompressed image. Disk work covers
reading and decompression or preparing and storing the frame. Request to
collection includes queueing and the wait until the worker collects the
result. Upload time measures CPU submission. Eviction and backup run from
the start of the GPU read to the end of the host copy. These intervals can
overlap. A frame can cross several boundaries.

For GPU timings, build with the additional `lumit-gpu/gpu-trace` feature
and set `LUMIT_GPU_TRACE` to the number of initial frames to inspect, up to 16.
The trace includes model and shadow passes, CPU preparation and allocations.
The model phase includes uploads. Use the individual upload times to tell
first use from steady drawing.
