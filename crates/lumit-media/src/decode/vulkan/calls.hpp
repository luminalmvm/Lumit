// The Vulkan calls this crate makes, found through the loader the renderer has
// open. Linking to that library would stop Lumit opening on a computer without
// it. Include this after FFmpeg's Vulkan header.
#pragma once

#define LUMIT_VK_CALLS(X)         \
  X(vkAllocateCommandBuffers)     \
  X(vkAllocateDescriptorSets)     \
  X(vkBeginCommandBuffer)         \
  X(vkCmdBindDescriptorSets)      \
  X(vkCmdBindPipeline)            \
  X(vkCmdCopyImage)               \
  X(vkCmdDispatch)                \
  X(vkCmdPipelineBarrier)         \
  X(vkCmdPushConstants)           \
  X(vkCreateCommandPool)          \
  X(vkCreateComputePipelines)     \
  X(vkCreateDescriptorPool)       \
  X(vkCreateDescriptorSetLayout)  \
  X(vkCreateFence)                \
  X(vkCreateImageView)            \
  X(vkCreatePipelineLayout)       \
  X(vkCreateSampler)              \
  X(vkCreateShaderModule)         \
  X(vkDestroyCommandPool)         \
  X(vkDestroyDescriptorPool)      \
  X(vkDestroyDescriptorSetLayout) \
  X(vkDestroyFence)               \
  X(vkDestroyImageView)           \
  X(vkDestroyPipeline)            \
  X(vkDestroyPipelineLayout)      \
  X(vkDestroySampler)             \
  X(vkDestroyShaderModule)        \
  X(vkEndCommandBuffer)           \
  X(vkGetDeviceQueue2)            \
  X(vkQueueSubmit)                \
  X(vkResetCommandBuffer)         \
  X(vkResetFences)                \
  X(vkSignalSemaphore)            \
  X(vkUpdateDescriptorSets)       \
  X(vkWaitForFences)              \
  X(vkWaitSemaphores)

// In a namespace, so no library in the process takes these for its own.
namespace lumit_vk {
bool find_calls(VkInstance instance, PFN_vkGetInstanceProcAddr find);
#define LUMIT_VK_CALL(name) extern PFN_##name name;
LUMIT_VK_CALLS(LUMIT_VK_CALL)
#undef LUMIT_VK_CALL
}  // namespace lumit_vk
using namespace lumit_vk;
