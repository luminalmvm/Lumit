#pragma once

#include <stdint.h>
#include <chrono>
#include "flutter/shell/platform/embedder/viewer_draws.h"

// Pointers belong to the desktop device lease and stay valid until close.
// A shared graphics queue supplies a host lock for the UI and renderer.
struct LumitVulkanDevice {
  void* instance;
  void* physical;
  void* device;
  void* queue;
  uint32_t family;
  uint32_t instance_extension_count;
  const char* const* instance_extensions;
  uint32_t device_extension_count;
  const char* const* device_extensions;
  const void* queue_lock;
  void (*acquire_queue)(const void*);
  void (*release_queue)(const void*);
};
using LumitOpenDesktop = void* (*)(const LumitVulkanDevice**);
using LumitCloseDesktop = void (*)(void*);
struct LumitVulkanImage {
  uint64_t image, timeline, ready;
  uint32_t width, height, format;
};
using LumitAcquireFrame = void* (*)(uint64_t, const LumitVulkanImage**);
using LumitReleaseFrame = void (*)(void*);

enum class LumitFrameEvent : uint32_t {
  kPresent,
  kDiscard,
  kWaitForImage,
  kReleaseWait,
  kSwapAcquire,
};

using LumitReportFrame = void (*)(uint64_t, uint64_t, LumitFrameEvent, uint64_t);

namespace lumit {
using FrameClock = std::chrono::steady_clock;
inline uint64_t ElapsedMicros(FrameClock::time_point start) {
  return static_cast<uint64_t>(std::chrono::duration_cast<std::chrono::microseconds>(
      FrameClock::now() - start).count());
}

struct FrameBatch {
  Draws images;
  uint64_t acquire_us{};
};

struct Presentation {
  LumitReportFrame report{};

  void Begin(FrameBatch& batch, FrameClock::time_point start) {
    batch.images.swap(viewer_draws);
    batch.acquire_us = ElapsedMicros(start);
  }

  void Draw(uint64_t token, uint64_t serial) {
    viewer_draws.emplace_back(token, serial);
  }

  bool End(FrameBatch& batch, bool presented = false, uint64_t cost = 0) {
    if (batch.images.empty()) return false;
    for (const auto& frame : batch.images) {
      report(frame.first, frame.second,
             presented ? LumitFrameEvent::kPresent : LumitFrameEvent::kDiscard, cost);
      report(frame.first, frame.second, LumitFrameEvent::kSwapAcquire, batch.acquire_us);
    }
    batch.images.clear();
    if (viewer_draws.empty()) viewer_draws.swap(batch.images);
    return presented;
  }
};
}
