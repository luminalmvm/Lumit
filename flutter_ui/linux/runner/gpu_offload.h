// Asking for the NVIDIA card on a laptop with two graphics cards. See
// gpu_device_match.h for why.
//
// NVIDIA's driver reads one environment variable, __NV_PRIME_RENDER_OFFLOAD,
// when a program opens its drawing context ("PRIME render offload"). With it
// set, Flutter's EGL context is made on the NVIDIA card, the same card the
// engine is on, and the hand-off is the ordinary one-card case. It has to be set
// before GTK starts, since that is when the context is made.
//
// It is only set on the machine that needs it, see lumit_wants_nvidia_offload
// in gpu_device_match.h. A driver that can't offload after all is meant to
// decline the display, so Mesa takes it as before and the worst case is the
// Viewer showing a message in place of the picture. NVIDIA's Wayland code does
// exactly that. Its X11 code isn't public, so LUMIT_NO_PRIME_OFFLOAD is there for
// a machine where it doesn't.

#ifndef RUNNER_GPU_OFFLOAD_H_
#define RUNNER_GPU_OFFLOAD_H_

// Call once, first thing in main(), before GTK.
void lumit_request_gpu_offload();

#endif  // RUNNER_GPU_OFFLOAD_H_
