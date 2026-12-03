#pragma once
#include <memory>

#include "desktop_device.h"
#include "dispatch.h"
#include "flutter/shell/platform/embedder/embedder.h"
namespace lumit {
// Enqueue a GPU-side wait before Skia samples the frame. Skia keeps the lease
// through the last draw and releases it even when the image is discarded.
inline bool AcquireViewerImage(const VulkanDispatch& vk, VkDevice device,
                               VkQueue queue, LumitAcquireFrame acquire,
                               LumitReleaseFrame release, int64_t token,
                               FlutterVulkanExternalImage* out) {
  const LumitVulkanImage* image{};
  void* owned = acquire(static_cast<uint64_t>(token), &image);
  if (!owned || !image) return false;
  struct RasterLease {
    VkDevice device;
    PFN_vkWaitForFences wait;
    PFN_vkDestroyFence destroy;
    VkFence fence;
    LumitReleaseFrame release;
    void* frame;
  };
  VkSemaphore ready = reinterpret_cast<VkSemaphore>(image->timeline);
  VkTimelineSemaphoreSubmitInfo timeline{
      VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO};
  timeline.waitSemaphoreValueCount = 1;
  timeline.pWaitSemaphoreValues = &image->ready;
  VkPipelineStageFlags stage = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
  VkSubmitInfo wait{VK_STRUCTURE_TYPE_SUBMIT_INFO};
  wait.pNext = &timeline;
  wait.waitSemaphoreCount = 1;
  wait.pWaitSemaphores = &ready;
  wait.pWaitDstStageMask = &stage;
  VkFenceCreateInfo ci{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
  VkFence fence{};
  if (vk.vkCreateFence(device, &ci, nullptr, &fence) != VK_SUCCESS ||
      vk.vkQueueSubmit(queue, 1, &wait, fence) != VK_SUCCESS) {
    if (fence) vk.vkDestroyFence(device, fence, nullptr);
    release(owned);
    return false;
  }
  out->image = image->image;
  out->width = image->width;
  out->height = image->height;
  out->format = image->format;
  out->user_data = new RasterLease{
      device, vk.vkWaitForFences, vk.vkDestroyFence, fence, release, owned};
  out->release = [](void* p) {
    std::unique_ptr<RasterLease> lease(static_cast<RasterLease*>(p));
    // Normally Skia has already completed the draw. A discarded image can
    // release earlier, while its queue wait still references the semaphore.
    lease->wait(lease->device, 1, &lease->fence, VK_TRUE, UINT64_MAX);
    lease->destroy(lease->device, lease->fence, nullptr);
    lease->release(lease->frame);
  };
  return true;
}
}  // namespace lumit
