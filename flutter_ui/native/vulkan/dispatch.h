#pragma once
#include <vulkan/vulkan.h>

namespace lumit {
// Resolve against the device that owns the images. Flutter and its plugins
// may carry their own Vulkan dispatch symbols in the very same shared library.
struct VulkanDispatch {
  PFN_vkGetInstanceProcAddr resolve{};
  PFN_vkAcquireNextImageKHR vkAcquireNextImageKHR{};
  PFN_vkAllocateCommandBuffers vkAllocateCommandBuffers{};
  PFN_vkBeginCommandBuffer vkBeginCommandBuffer{};
  PFN_vkCmdPipelineBarrier vkCmdPipelineBarrier{};
  PFN_vkCreateCommandPool vkCreateCommandPool{};
  PFN_vkCreateFence vkCreateFence{};
  PFN_vkCreateSemaphore vkCreateSemaphore{};
  PFN_vkCreateSwapchainKHR vkCreateSwapchainKHR{};
  PFN_vkDestroyCommandPool vkDestroyCommandPool{};
  PFN_vkDestroyFence vkDestroyFence{};
  PFN_vkDestroySemaphore vkDestroySemaphore{};
  PFN_vkDestroySurfaceKHR vkDestroySurfaceKHR{};
  PFN_vkDestroySwapchainKHR vkDestroySwapchainKHR{};
  PFN_vkEndCommandBuffer vkEndCommandBuffer{};
  PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR
      vkGetPhysicalDeviceSurfaceCapabilitiesKHR{};
  PFN_vkGetPhysicalDeviceSurfaceFormatsKHR
      vkGetPhysicalDeviceSurfaceFormatsKHR{};
  PFN_vkGetPhysicalDeviceSurfaceSupportKHR
      vkGetPhysicalDeviceSurfaceSupportKHR{};
  PFN_vkGetSwapchainImagesKHR vkGetSwapchainImagesKHR{};
  PFN_vkQueuePresentKHR vkQueuePresentKHR{};
  PFN_vkQueueSubmit vkQueueSubmit{};
  PFN_vkQueueWaitIdle vkQueueWaitIdle{};
  PFN_vkResetFences vkResetFences{};
  PFN_vkWaitForFences vkWaitForFences{};
  bool Load(VkInstance instance, VkDevice device,
            PFN_vkGetInstanceProcAddr get) {
    resolve = get;
    if (!get) return false;
    auto device_proc = reinterpret_cast<PFN_vkGetDeviceProcAddr>(
        get(instance, "vkGetDeviceProcAddr"));
    if (!device_proc) return false;
    vkDestroySurfaceKHR = reinterpret_cast<PFN_vkDestroySurfaceKHR>(
        get(instance, "vkDestroySurfaceKHR"));
    vkGetPhysicalDeviceSurfaceCapabilitiesKHR =
        reinterpret_cast<PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>(
            get(instance, "vkGetPhysicalDeviceSurfaceCapabilitiesKHR"));
    vkGetPhysicalDeviceSurfaceFormatsKHR =
        reinterpret_cast<PFN_vkGetPhysicalDeviceSurfaceFormatsKHR>(
            get(instance, "vkGetPhysicalDeviceSurfaceFormatsKHR"));
    vkGetPhysicalDeviceSurfaceSupportKHR =
        reinterpret_cast<PFN_vkGetPhysicalDeviceSurfaceSupportKHR>(
            get(instance, "vkGetPhysicalDeviceSurfaceSupportKHR"));
    vkAcquireNextImageKHR = reinterpret_cast<PFN_vkAcquireNextImageKHR>(
        device_proc(device, "vkAcquireNextImageKHR"));
    vkAllocateCommandBuffers = reinterpret_cast<PFN_vkAllocateCommandBuffers>(
        device_proc(device, "vkAllocateCommandBuffers"));
    vkBeginCommandBuffer = reinterpret_cast<PFN_vkBeginCommandBuffer>(
        device_proc(device, "vkBeginCommandBuffer"));
    vkCmdPipelineBarrier = reinterpret_cast<PFN_vkCmdPipelineBarrier>(
        device_proc(device, "vkCmdPipelineBarrier"));
    vkCreateCommandPool = reinterpret_cast<PFN_vkCreateCommandPool>(
        device_proc(device, "vkCreateCommandPool"));
    vkCreateFence = reinterpret_cast<PFN_vkCreateFence>(
        device_proc(device, "vkCreateFence"));
    vkCreateSemaphore = reinterpret_cast<PFN_vkCreateSemaphore>(
        device_proc(device, "vkCreateSemaphore"));
    vkCreateSwapchainKHR = reinterpret_cast<PFN_vkCreateSwapchainKHR>(
        device_proc(device, "vkCreateSwapchainKHR"));
    vkDestroyCommandPool = reinterpret_cast<PFN_vkDestroyCommandPool>(
        device_proc(device, "vkDestroyCommandPool"));
    vkDestroyFence = reinterpret_cast<PFN_vkDestroyFence>(
        device_proc(device, "vkDestroyFence"));
    vkDestroySemaphore = reinterpret_cast<PFN_vkDestroySemaphore>(
        device_proc(device, "vkDestroySemaphore"));
    vkDestroySwapchainKHR = reinterpret_cast<PFN_vkDestroySwapchainKHR>(
        device_proc(device, "vkDestroySwapchainKHR"));
    vkEndCommandBuffer = reinterpret_cast<PFN_vkEndCommandBuffer>(
        device_proc(device, "vkEndCommandBuffer"));
    vkGetSwapchainImagesKHR = reinterpret_cast<PFN_vkGetSwapchainImagesKHR>(
        device_proc(device, "vkGetSwapchainImagesKHR"));
    vkQueuePresentKHR = reinterpret_cast<PFN_vkQueuePresentKHR>(
        device_proc(device, "vkQueuePresentKHR"));
    vkQueueSubmit = reinterpret_cast<PFN_vkQueueSubmit>(
        device_proc(device, "vkQueueSubmit"));
    vkQueueWaitIdle = reinterpret_cast<PFN_vkQueueWaitIdle>(
        device_proc(device, "vkQueueWaitIdle"));
    vkResetFences = reinterpret_cast<PFN_vkResetFences>(
        device_proc(device, "vkResetFences"));
    vkWaitForFences = reinterpret_cast<PFN_vkWaitForFences>(
        device_proc(device, "vkWaitForFences"));
    return vkAcquireNextImageKHR && vkAllocateCommandBuffers &&
           vkBeginCommandBuffer && vkCmdPipelineBarrier &&
           vkCreateCommandPool && vkCreateFence && vkCreateSemaphore &&
           vkCreateSwapchainKHR && vkDestroyCommandPool && vkDestroyFence &&
           vkDestroySemaphore && vkDestroySurfaceKHR && vkDestroySwapchainKHR &&
           vkEndCommandBuffer && vkGetPhysicalDeviceSurfaceCapabilitiesKHR &&
           vkGetPhysicalDeviceSurfaceFormatsKHR &&
           vkGetPhysicalDeviceSurfaceSupportKHR && vkGetSwapchainImagesKHR &&
           vkQueuePresentKHR && vkQueueSubmit && vkQueueWaitIdle &&
           vkResetFences && vkWaitForFences;
  }
};
}  // namespace lumit
