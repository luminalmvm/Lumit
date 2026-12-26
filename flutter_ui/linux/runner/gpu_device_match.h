// Whether to ask for the NVIDIA card on a laptop with two graphics cards.
//
// The engine asks Vulkan for the fast card. GTK makes the window's drawing
// context on whichever card the desktop gave it. Asked once, before GTK starts
// (gpu_offload.cc), so that both are on the same one.
//
// Kept free of GTK and EGL (the C++ standard library and nothing else), so
// gpu_device_match_test.cc runs it on any machine with a compiler.

#ifndef RUNNER_GPU_DEVICE_MATCH_H_
#define RUNNER_GPU_DEVICE_MATCH_H_

#include <cstdint>
#include <string>
#include <vector>

// One graphics card as the PCI bus lists it: who made it, and which kernel
// driver has it ("i915", "amdgpu", "nouveau", "nvidia"), empty when none.
struct LumitPciGpu {
  uint32_t vendor = 0;
  std::string driver;
};

constexpr uint32_t kLumitPciVendorNvidia = 0x10de;

// Whether to ask NVIDIA's driver to draw Flutter on its card ("PRIME render
// offload"), decided before GTK starts.
//
// Yes only on the machine the crash happened on: an NVIDIA card run by
// NVIDIA's own driver, sitting beside a card from somebody else. Every other
// machine is left exactly as it was:
//
//   * one card, of any make: there is nothing to disagree about.
//   * NVIDIA under nouveau: that is a Mesa driver, and the variable this sets
//     is one only NVIDIA's own driver reads.
//   * `already_chosen`: somebody set the offload variable themselves, to either
//     value. Their choice stands.
//   * `opted_out`: LUMIT_NO_PRIME_OFFLOAD is set.
inline bool lumit_wants_nvidia_offload(const std::vector<LumitPciGpu>& gpus,
                                       bool already_chosen, bool opted_out) {
  if (already_chosen || opted_out) {
    return false;
  }
  bool nvidia = false;
  bool another = false;
  for (const LumitPciGpu& gpu : gpus) {
    if (gpu.vendor == kLumitPciVendorNvidia) {
      nvidia = nvidia || gpu.driver == "nvidia";
    } else {
      another = true;
    }
  }
  return nvidia && another;
}

#endif  // RUNNER_GPU_DEVICE_MATCH_H_
