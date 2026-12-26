#include "swapchain.h"

#include <algorithm>

namespace lumit {

VulkanSwapchain::VulkanSwapchain(const VulkanDispatch& vk,
                                 VkPhysicalDevice physical, VkDevice device,
                                 uint32_t family, VkQueue queue,
                                 VkSurfaceKHR surface)
    : vk_(vk),
      physical_(physical),
      device_(device),
      family_(family),
      queue_(queue),
      surface_(surface) {}

VulkanSwapchain::~VulkanSwapchain() { Release(); }

void VulkanSwapchain::Release(VkSwapchainKHR* retired) {
  if (!swapchain_) return;
  vk_.vkQueueWaitIdle(queue_);
  for (const auto& slot : slots_) {
    vk_.vkDestroyFence(device_, slot.consumed, nullptr);
    vk_.vkDestroySemaphore(device_, slot.acquired, nullptr);
  }
  for (const auto& image : images_)
    vk_.vkDestroySemaphore(device_, image.ready, nullptr);
  slots_.clear();
  images_.clear();
  vk_.vkDestroyCommandPool(device_, pool_, nullptr);
  if (retired)
    *retired = swapchain_;
  else
    vk_.vkDestroySwapchainKHR(device_, swapchain_, nullptr);
  pool_ = VK_NULL_HANDLE;
  swapchain_ = VK_NULL_HANDLE;
  acquired_ = UINT32_MAX;
  slot_ = 0;
  rebuild_ = true;
}

VkResult VulkanSwapchain::Configure(VkExtent2D size) {
  VkSurfaceCapabilitiesKHR caps;
  auto result =
      vk_.vkGetPhysicalDeviceSurfaceCapabilitiesKHR(physical_, surface_, &caps);
  if (result != VK_SUCCESS) return result;
  if (caps.currentExtent.width != UINT32_MAX &&
      (caps.currentExtent.width != size.width ||
       caps.currentExtent.height != size.height))
    return VK_ERROR_OUT_OF_DATE_KHR;
  if (size.width < caps.minImageExtent.width ||
      size.width > caps.maxImageExtent.width ||
      size.height < caps.minImageExtent.height ||
      size.height > caps.maxImageExtent.height)
    return VK_ERROR_OUT_OF_DATE_KHR;
  uint32_t count = 0;
  result = vk_.vkGetPhysicalDeviceSurfaceFormatsKHR(physical_, surface_, &count,
                                                    nullptr);
  if (result != VK_SUCCESS || !count)
    return result == VK_SUCCESS ? VK_ERROR_FORMAT_NOT_SUPPORTED : result;
  std::vector<VkSurfaceFormatKHR> formats(count);
  result = vk_.vkGetPhysicalDeviceSurfaceFormatsKHR(physical_, surface_, &count,
                                                    formats.data());
  if (result != VK_SUCCESS) return result;
  auto selected =
      std::find_if(formats.begin(), formats.begin() + count, [](auto f) {
        return f.colorSpace == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR &&
               (f.format == VK_FORMAT_B8G8R8A8_UNORM ||
                f.format == VK_FORMAT_R8G8B8A8_UNORM ||
                f.format == VK_FORMAT_UNDEFINED);
      });
  if (selected == formats.begin() + count) return VK_ERROR_FORMAT_NOT_SUPPORTED;

  // Flutter's Skia embedder wraps this image with these usage flags.
  constexpr VkImageUsageFlags usage =
      VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
      VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT;
  if ((caps.supportedUsageFlags & usage) != usage)
    return VK_ERROR_FORMAT_NOT_SUPPORTED;
  // The window keeps its last picture until the new swapchain has one.
  VkSwapchainKHR retired{};
  Release(&retired);
  VkSwapchainCreateInfoKHR info{VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR};
  info.surface = surface_;
  info.minImageCount = std::max(caps.minImageCount, 3u);
  if (caps.maxImageCount)
    info.minImageCount = std::min(info.minImageCount, caps.maxImageCount);
  info.imageFormat = selected->format == VK_FORMAT_UNDEFINED
                         ? VK_FORMAT_B8G8R8A8_UNORM
                         : selected->format;
  info.imageColorSpace = selected->colorSpace;
  info.imageExtent = size;
  info.imageArrayLayers = 1;
  info.imageUsage = usage;
  info.imageSharingMode = VK_SHARING_MODE_EXCLUSIVE;
  info.preTransform = caps.currentTransform;
  // Opaque unless the window is see-through, since blending the whole window
  // costs the desktop. The lowest bit left is the one taken.
  constexpr VkCompositeAlphaFlagsKHR blended =
      VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR |
      VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR;
  auto alpha = caps.supportedCompositeAlpha;
  solid_ = !(alpha & blended);
  if (see_through_ && !solid_) alpha &= blended;
  info.compositeAlpha =
      static_cast<VkCompositeAlphaFlagBitsKHR>(alpha & (0u - alpha));
  info.presentMode = VK_PRESENT_MODE_FIFO_KHR;
  info.clipped = VK_TRUE;
  info.oldSwapchain = retired;
  result = vk_.vkCreateSwapchainKHR(device_, &info, nullptr, &swapchain_);
  if (retired) vk_.vkDestroySwapchainKHR(device_, retired, nullptr);
  if (result != VK_SUCCESS) return result;
  extent_ = size;
  format_ = info.imageFormat;
  VkCommandPoolCreateInfo pool{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
  pool.queueFamilyIndex = family_;
  result = vk_.vkCreateCommandPool(device_, &pool, nullptr, &pool_);
  if (result != VK_SUCCESS) return result;
  result = vk_.vkGetSwapchainImagesKHR(device_, swapchain_, &count, nullptr);
  if (result != VK_SUCCESS) return result;
  std::vector<VkImage> handles(count);
  result =
      vk_.vkGetSwapchainImagesKHR(device_, swapchain_, &count, handles.data());
  if (result != VK_SUCCESS) return result;
  images_.resize(count);
  slots_.resize(count);
  VkSemaphoreCreateInfo semaphore{VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO};
  VkFenceCreateInfo fence{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
  fence.flags = VK_FENCE_CREATE_SIGNALED_BIT;
  for (uint32_t i = 0; i < count; ++i) {
    auto& image = images_[i];
    image.image = handles[i];
    if ((result = vk_.vkCreateSemaphore(device_, &semaphore, nullptr,
                                        &image.ready)) != VK_SUCCESS ||
        (result = vk_.vkCreateSemaphore(device_, &semaphore, nullptr,
                                        &slots_[i].acquired)) != VK_SUCCESS ||
        (result = vk_.vkCreateFence(device_, &fence, nullptr,
                                    &slots_[i].consumed)) != VK_SUCCESS)
      return result;
    VkCommandBufferAllocateInfo alloc{
        VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};
    alloc.commandPool = pool_;
    alloc.commandBufferCount = 1;
    result = vk_.vkAllocateCommandBuffers(device_, &alloc, &image.to_present);
    if (result != VK_SUCCESS) return result;
    VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    // Reacquiring a WSI image orders the GPU work. Its previous submission
    // may still be pending from the host's perspective.
    begin.flags = VK_COMMAND_BUFFER_USAGE_SIMULTANEOUS_USE_BIT;
    result = vk_.vkBeginCommandBuffer(image.to_present, &begin);
    if (result != VK_SUCCESS) return result;
    VkImageMemoryBarrier barrier{VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
    barrier.srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    barrier.oldLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    barrier.newLayout = VK_IMAGE_LAYOUT_PRESENT_SRC_KHR;
    barrier.srcQueueFamilyIndex = barrier.dstQueueFamilyIndex =
        VK_QUEUE_FAMILY_IGNORED;
    barrier.image = image.image;
    barrier.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
    vk_.vkCmdPipelineBarrier(image.to_present,
                             VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT,
                             VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0,
                             nullptr, 0, nullptr, 1, &barrier);
    result = vk_.vkEndCommandBuffer(image.to_present);
    if (result != VK_SUCCESS) return result;
  }
  rebuild_ = false;
  return VK_SUCCESS;
}

VkResult VulkanSwapchain::Acquire(VkExtent2D size, VkImage* image,
                                  VkFormat* format) {
  if (!size.width || !size.height) return VK_NOT_READY;
  if (acquired_ != UINT32_MAX) return VK_NOT_READY;
  if (rebuild_ || extent_.width != size.width ||
      extent_.height != size.height) {
    const auto status = Configure(size);
    if (status != VK_SUCCESS) {
      rebuild_ = true;
      return status;
    }
  }
  auto& slot = slots_[slot_];
  auto status =
      vk_.vkWaitForFences(device_, 1, &slot.consumed, VK_TRUE, UINT64_MAX);
  if (status != VK_SUCCESS) return status;
  uint32_t index;
  status = vk_.vkAcquireNextImageKHR(device_, swapchain_, 50'000'000,
                                     slot.acquired, VK_NULL_HANDLE, &index);
  if (status == VK_ERROR_OUT_OF_DATE_KHR) rebuild_ = true;
  if (status != VK_SUCCESS && status != VK_SUBOPTIMAL_KHR) return status;
  if (status == VK_SUBOPTIMAL_KHR) rebuild_ = true;
  status = vk_.vkResetFences(device_, 1, &slot.consumed);
  if (status != VK_SUCCESS) {
    rebuild_ = true;
    return status;
  }
  // Put the acquire wait on the graphics queue before handing the image to
  // Flutter. No CPU image copy or queue-idle wait on ordinary frames.
  const VkPipelineStageFlags stage = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
  VkSubmitInfo wait{VK_STRUCTURE_TYPE_SUBMIT_INFO};
  wait.waitSemaphoreCount = 1;
  wait.pWaitSemaphores = &slot.acquired;
  wait.pWaitDstStageMask = &stage;
  status = vk_.vkQueueSubmit(queue_, 1, &wait, slot.consumed);
  if (status != VK_SUCCESS) {
    rebuild_ = true;
    return status;
  }
  acquired_ = index;
  *image = images_[index].image;
  *format = format_;
  return VK_SUCCESS;
}

VkResult VulkanSwapchain::Present(VkImage texture) {
  if (acquired_ == UINT32_MAX || images_[acquired_].image != texture)
    return VK_ERROR_INITIALIZATION_FAILED;
  const auto& image = images_[acquired_];
  VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO};
  submit.commandBufferCount = 1;
  submit.pCommandBuffers = &image.to_present;
  submit.signalSemaphoreCount = 1;
  submit.pSignalSemaphores = &image.ready;
  auto status = vk_.vkQueueSubmit(queue_, 1, &submit, VK_NULL_HANDLE);
  if (status == VK_SUCCESS) {
    VkPresentInfoKHR present{VK_STRUCTURE_TYPE_PRESENT_INFO_KHR};
    present.waitSemaphoreCount = 1;
    present.pWaitSemaphores = &image.ready;
    present.swapchainCount = 1;
    present.pSwapchains = &swapchain_;
    present.pImageIndices = &acquired_;
    status = vk_.vkQueuePresentKHR(queue_, &present);
  }
  if (status != VK_SUCCESS) rebuild_ = true;
  acquired_ = UINT32_MAX;
  slot_ = (slot_ + 1) % slots_.size();
  return status;
}

}  // namespace lumit
