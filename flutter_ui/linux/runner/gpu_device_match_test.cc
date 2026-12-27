// The two-graphics-card decision, tested without a graphics card.
//
// gpu_device_match.h decides whether to ask NVIDIA's driver to draw the window.
// Getting it wrong only shows on hardware the people writing this do not have,
// so it is checked here against the machines that matter.
//
// This is a program, not a test-framework file: it has no dependency but the
// compiler, so it runs anywhere. CI builds and runs it in the `flutter-linux`
// job. By hand, from this directory:
//
//     c++ -std=c++17 -Wall -Wextra -Werror gpu_device_match_test.cc -o t && ./t
//
// It prints the first check that fails and exits non-zero, or prints one line
// and exits 0.

#include "gpu_device_match.h"

#include <cstdio>
#include <cstdlib>

namespace {

int failures = 0;

void Check(bool ok, const char* what) {
  if (!ok) {
    std::fprintf(stderr, "FAILED: %s\n", what);
    failures++;
  }
}

void OffloadTests() {
  const LumitPciGpu intel{0x8086, "i915"};
  const LumitPciGpu amd{0x1002, "amdgpu"};
  const LumitPciGpu nvidia{kLumitPciVendorNvidia, "nvidia"};
  const LumitPciGpu nouveau{kLumitPciVendorNvidia, "nouveau"};
  const LumitPciGpu unbound{kLumitPciVendorNvidia, ""};

  Check(lumit_wants_nvidia_offload({intel, nvidia}, false, false),
        "Intel beside NVIDIA's driver asks for offload");
  Check(lumit_wants_nvidia_offload({nvidia, amd}, false, false),
        "AMD beside NVIDIA's driver asks for offload, in either order");

  // Single-card machines are untouched, whatever the card.
  Check(!lumit_wants_nvidia_offload({nvidia}, false, false),
        "NVIDIA alone is left alone");
  Check(!lumit_wants_nvidia_offload({intel}, false, false),
        "Intel alone is left alone");
  Check(!lumit_wants_nvidia_offload({}, false, false),
        "a machine that lists no card is left alone");
  Check(!lumit_wants_nvidia_offload({nvidia, nvidia}, false, false),
        "two NVIDIA cards have nothing to offload from");

  // The variable is one only NVIDIA's own driver reads.
  Check(!lumit_wants_nvidia_offload({intel, nouveau}, false, false),
        "NVIDIA under nouveau is left alone");
  Check(!lumit_wants_nvidia_offload({intel, unbound}, false, false),
        "an NVIDIA card with no driver is left alone");
  Check(!lumit_wants_nvidia_offload({intel, amd}, false, false),
        "two cards with no NVIDIA are left alone");

  // Somebody else has already decided.
  Check(!lumit_wants_nvidia_offload({intel, nvidia}, true, false),
        "an offload variable already set is respected");
  Check(!lumit_wants_nvidia_offload({intel, nvidia}, false, true),
        "the opt-out is respected");
}

}  // namespace

int main() {
  OffloadTests();
  if (failures != 0) {
    std::fprintf(stderr, "gpu_device_match_test: %d check(s) failed\n",
                 failures);
    return EXIT_FAILURE;
  }
  std::printf("gpu_device_match_test: all checks passed\n");
  return EXIT_SUCCESS;
}
