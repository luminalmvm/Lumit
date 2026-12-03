# Vulkan desktop build

The desktop shell, viewer and Rust renderer share one Vulkan device. A decoded
NV12 picture can stay on that device through colour conversion, compositing
and presentation. The shell uses the normal Flutter platform runner for input,
plugins and window management. It presents to a Win32 surface or a GTK child
surface on X11 or Wayland. The standard Windows package is the D3D12 reference.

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
3. Use FFmpeg 8.1.4 headers and shared libraries. Apply
   `crates/lumit-media/src/decode/vulkan/ffmpeg-8.1.4-video-formats.patch`
   in the FFmpeg source tree before building. Keep the FFmpeg build configuration
   and C runtime consistent across libraries. The patch checks the device's
   supported image usages and creation flags for the actual decode profile.
4. Build the ordinary Lumit release bundle from this source tree, including
   its updated runner. Copy the bundle to a new directory. Separately run
   `cargo build --release --locked -p lumit_bridge --features desktop-vulkan`
   with the Vulkan SDK, `glslc`, and the matching FFmpeg headers and libraries.
   Replace the Flutter shell and Rust bridge **in the copy** with the two
   builds above. The Windows package uses `lib/flutter_windows.dll` and
   `lib/lumit_bridge.dll`. Linux uses `lib/libflutter_linux_gtk.so` and
   `lib/liblumit_bridge.so`. Package the matching FFmpeg runtime where the
   bridge loads its dependencies.

## Verify the handoffs

- Set `LUMIT_VULKAN_TEST_MEDIA` to an 8-bit HEVC source and
  `LUMIT_VULKAN_TEST_INDEX` to a writable index cache directory. Run the
  ignored `exact_gpu_frames_agree_with_software_after_seeking` test in
  `lumit-media`, then `decode_on_compositor_device` and
  `cut_renders_resident_video_after_a_seek` in `lumit-render`.
  For each, use `cargo test --release -p <crate> --features desktop-vulkan --lib <name> -- --ignored`.
- The CMake project under `tests` presents Flutter frames to a real window,
  resizes it and checks for continued presentation. Configure it with a JIT
  `FLUTTER_EMBEDDER_DIR`, `FLUTTER_ICU_DATA`, and `FLUTTER_TEST_ASSETS`
  containing the compiled kernel for `tests/animate.dart`. Run `ctest -V`.
  Linux can run this on X11 and Wayland separately.
- For a Windows application smoke test, set `LUMIT_VULKAN_TRACE` to a writable
  file. Open a project with visible video. The events `windowPresent` and
  `viewerPresent` identify the first window presentation and the first one
  containing a sampled viewer image. Enable the Vulkan validation layer to
  check the image lifetimes and queue synchronization through shutdown.
