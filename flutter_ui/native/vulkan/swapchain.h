#pragma once

#include <cstdint>
#include <vector>

#include "dispatch.h"

namespace lumit {

// The graphics queue must also support presentation to surface. The caller
// owns the Vulkan handles and serializes access to the queue with its renderer.
// Construct and use the swapchain on the raster thread.
class VulkanSwapchain {
 public:
  VulkanSwapchain(const VulkanDispatch& vk, VkPhysicalDevice physical,
                  VkDevice device, uint32_t family, VkQueue queue,
                  VkSurfaceKHR surface);
  ~VulkanSwapchain();
  VulkanSwapchain(const VulkanSwapchain&) = delete;
  VulkanSwapchain& operator=(const VulkanSwapchain&) = delete;

  // Acquire queues the WSI wait before the renderer submits to the same queue.
  // Skip the frame on VK_NOT_READY or VK_ERROR_OUT_OF_DATE_KHR.
  VkResult Acquire(VkExtent2D size, VkImage* image, VkFormat* format);
  // The renderer must have submitted its writes in COLOR_ATTACHMENT_OPTIMAL.
  VkResult Present(VkImage image);
  VkExtent2D extent() const { return extent_; }
  // Abandon an acquired backing store that Flutter never presented.
  void Discard() { Release(); }

 private:
  struct Image {
    VkImage image{};
    VkCommandBuffer to_present{};
    VkSemaphore ready{};
  };
  struct Slot {
    VkSemaphore acquired{};
    VkFence consumed{};
  };

  VkResult Configure(VkExtent2D size);
  void Release();
  VulkanDispatch vk_;
  VkPhysicalDevice physical_;
  VkDevice device_;
  uint32_t family_;
  VkQueue queue_;
  VkSurfaceKHR surface_;
  VkSwapchainKHR swapchain_{};
  VkCommandPool pool_{};
  std::vector<Image> images_;
  std::vector<Slot> slots_;
  VkExtent2D extent_{};
  VkFormat format_{};
  size_t slot_{};
  uint32_t acquired_{UINT32_MAX};
  bool rebuild_{true};
};

}  // namespace lumit
