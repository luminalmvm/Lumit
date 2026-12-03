# Vulkan desktop build

The desktop shell, viewer and Rust renderer share one Vulkan device. A decoded
video picture can stay on that device through colour conversion, compositing
and presentation. The shell uses the normal Flutter platform runner for input,
plugins and window management. It presents to a Win32 surface or a GTK child
surface on X11 or Wayland. The standard Windows package is the D3D12 reference.

The Cut preview keeps active footage, ordinary effects and overlays on the GPU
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

## Build a separate package

1. Prepare a Flutter source checkout at
   `6655482ec06e547f90abf8ae7590466f4415978d`. Sync its engine dependencies
   using `engine/scripts/standard.gclient` and `gclient sync`.
   Run `python flutter_ui/native/vulkan/prepare_engine.py <flutter-checkout>`
   from Lumit. The script verifies the revision and can be run again after an
   edit to the native sources here.
2. From the checkout's `engine/src`, run
   `python flutter/tools/gn --runtime-mode release --no-lto --enable-vulkan --embedder-for-target`.
   Build `flutter_windows` or `flutter_linux_gtk` using
   `ninja -C out/host_release <target>`. The Linux build uses GTK 3, X11,
   Xext and Wayland client development headers. Windows uses the Visual Studio
   toolchain and the Vulkan SDK.
3. Use FFmpeg 9.1 headers and shared libraries. Apply
   `crates/lumit-media/src/decode/vulkan/ffmpeg-9.1-video-formats.patch`
   in the FFmpeg source tree before building. Keep the FFmpeg build configuration
   and C runtime consistent across libraries. When linking shared Linux
   libraries with an explicit `FFMPEG_LIBS_DIR`, set `FFMPEG_LINK_MODE=dynamic`.
   The patch checks the device's supported image usages and creation flags for
   the actual decode or encode profile.
4. Build the bridge with `cargo build --release --locked -p lumit_bridge --features desktop-vulkan`
   using the Vulkan SDK, `glslc`, and the matching FFmpeg headers and libraries.
   Set `LUMIT_PREBUILT_BRIDGE` to the absolute path of this shared library and
   `LUMIT_VULKAN_FLUTTER_ENGINE` to the shell built in step 2. Configure a
   fresh Flutter build directory with both variables set. From `flutter_ui`
   run `flutter build windows --release` or `flutter build linux --release`.
   CMake installs the pair in the bundle's `lib` directory. Package the matching
   FFmpeg runtime where the bridge loads its dependencies. Use a separate bundle
   directory for each backend to keep the reference build available.

## Verify the handoffs

- Set `LUMIT_VULKAN_TEST_MEDIA` to an 8-bit or Main 10 HEVC source and
  `LUMIT_VULKAN_TEST_INDEX` to a writable index cache directory. Run the
  ignored `exact_gpu_frames_agree_with_software_after_seeking` test in
  `lumit-media`, then `decode_on_compositor_device` and
  `cut_renders_resident_video_after_a_seek` in `lumit-render`.
  For each, use `cargo test --release -p <crate> --features desktop-vulkan --lib <name> -- --ignored`.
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
  resizes it and checks for continued presentation. Configure it with a JIT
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
