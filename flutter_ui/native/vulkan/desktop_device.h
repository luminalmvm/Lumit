#pragma once

#include <stdint.h>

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
