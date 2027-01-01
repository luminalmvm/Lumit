#include <memory>
#include <vector>
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext_vulkan.h>
}
#include "calls.hpp"
#include "av1.hpp"

namespace lumit_vk {
#define LUMIT_VK_CALL(name) PFN_##name name{};
LUMIT_VK_CALLS(LUMIT_VK_CALL)
#undef LUMIT_VK_CALL
}  // namespace lumit_vk

namespace {
struct DeviceLease {
  void* owner;
  void (*release)(void*);
  VkPhysicalDeviceVideoMaintenance1FeaturesKHR maintenance{
      VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VIDEO_MAINTENANCE_1_FEATURES_KHR};
#ifdef VK_KHR_video_maintenance2
  VkPhysicalDeviceVideoMaintenance2FeaturesKHR inline_params{
      VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VIDEO_MAINTENANCE_2_FEATURES_KHR};
#endif
  std::vector<const char*> instance_extensions, device_extensions;
  VkPhysicalDeviceVulkan11Features features11{};
  VkPhysicalDeviceVulkan12Features features12{};
  VkPhysicalDeviceVulkan13Features features13{};
#ifdef VK_KHR_shader_expect_assume
  VkPhysicalDeviceShaderExpectAssumeFeaturesKHR expect{
      VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_EXPECT_ASSUME_FEATURES_KHR};
#endif
#ifdef VK_KHR_video_decode_vp9
  VkPhysicalDeviceVideoDecodeVP9FeaturesKHR vp9{
      VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VIDEO_DECODE_VP9_FEATURES_KHR};
#endif
  DeviceLease(void* p, void (*f)(void*)) : owner(p), release(f) {}
  ~DeviceLease() { release(owner); }
};
}  // namespace

// The process has one loader and it stays open, so once is enough.
bool lumit_vk::find_calls(VkInstance instance, PFN_vkGetInstanceProcAddr find) {
  if (!find) return false;
  static const bool found = [&] {
#define LUMIT_VK_CALL(name) \
  if (!(name = reinterpret_cast<PFN_##name>(find(instance, #name)))) return false;
    LUMIT_VK_CALLS(LUMIT_VK_CALL)
#undef LUMIT_VK_CALL
    return true;
  }();
  return found;
}

// The caller holds a reference to the wgpu device. FFmpeg never creates or
// destroys these Vulkan handles. Its queue index zero is reserved for media.
extern "C" int lumit_vk_attach_device(
    AVBufferRef* ref, PFN_vkGetInstanceProcAddr loader, VkInstance instance,
    VkPhysicalDevice physical,
    VkDevice device, const VkPhysicalDeviceFeatures* core,
    const VkPhysicalDeviceVulkan11Features* features11,
    const VkPhysicalDeviceVulkan12Features* features12,
    const VkPhysicalDeviceVulkan13Features* features13, bool expect_assume,
    const char* const* instance_ext, size_t instance_count,
    const char* const* device_ext, size_t device_count, uint32_t graphics,
    uint32_t decode, uint32_t* decode_operations, bool guard_av1, uint32_t encode,
    uint32_t encode_operations, void* owner, void (*release)(void*)) {
  auto& operations = *decode_operations;
  auto* ctx = reinterpret_cast<AVHWDeviceContext*>(ref->data);
  auto* hw = static_cast<AVVulkanDeviceContext*>(ctx->hwctx);
  DeviceLease* lease = new (std::nothrow) DeviceLease(owner, release);
  if (!lease) {
    release(owner);
    return AVERROR(ENOMEM);
  }
  ctx->user_opaque = lease;
  ctx->free = [](AVHWDeviceContext* ctx) {
    delete static_cast<DeviceLease*>(ctx->user_opaque);
  };
  if (!find_calls(instance, loader)) return AVERROR(ENOSYS);
  try {
    lease->instance_extensions.assign(instance_ext,
                                      instance_ext + instance_count);
    lease->device_extensions.assign(device_ext, device_ext + device_count);
  } catch (const std::bad_alloc&) {
    return AVERROR(ENOMEM);
  }
  hw->inst = instance;
  hw->phys_dev = physical;
  hw->act_dev = device;
  hw->get_proc_addr = loader;
  hw->enabled_inst_extensions = lease->instance_extensions.data();
  hw->nb_enabled_inst_extensions = static_cast<int>(instance_count);
  hw->enabled_dev_extensions = lease->device_extensions.data();
  hw->nb_enabled_dev_extensions = static_cast<int>(device_count);
  hw->device_features = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2};
  hw->device_features.features = *core;
  lease->features11 = *features11;
  lease->features12 = *features12;
  lease->features13 = *features13;
  hw->device_features.pNext = &lease->features11;
  lease->features11.pNext = &lease->features12;
  lease->features12.pNext = &lease->features13;
  lease->features13.pNext = nullptr;
  if (guard_av1) {
#ifdef VK_KHR_video_maintenance2
    lease->inline_params.videoMaintenance2 = VK_TRUE;
    lease->features13.pNext = &lease->inline_params;
    if (!lumit_vk::av1::attach(*hw))
#endif
      operations &= ~VK_VIDEO_CODEC_OPERATION_DECODE_AV1_BIT_KHR;
  }
#ifdef VK_KHR_shader_expect_assume
  if (expect_assume) {
    lease->expect.shaderExpectAssume = VK_TRUE;
    lease->expect.pNext = lease->features13.pNext;
    lease->features13.pNext = &lease->expect;
  }
#endif
#ifdef VK_KHR_video_decode_vp9
  if (operations & VK_VIDEO_CODEC_OPERATION_DECODE_VP9_BIT_KHR) {
    lease->vp9.pNext = lease->features13.pNext;
    lease->vp9.videoDecodeVP9 = VK_TRUE;
    lease->features13.pNext = &lease->vp9;
  }
#endif
  hw->nb_qf = graphics == decode ? 1 : 2;
  auto& process = hw->qf[0];
  process.idx = static_cast<int>(graphics);
  process.num = 1;
  const auto process_flags =
      VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_TRANSFER_BIT | VK_QUEUE_COMPUTE_BIT;
  process.flags = static_cast<VkQueueFlagBits>(process_flags);
  if (operations) {
    auto& video = hw->qf[hw->nb_qf - 1];
    video.idx = static_cast<int>(decode);
    video.num = 1;
    video.flags =
        static_cast<VkQueueFlagBits>(video.flags | VK_QUEUE_VIDEO_DECODE_BIT_KHR);
    video.video_caps = static_cast<VkVideoCodecOperationFlagBitsKHR>(operations);
  }
  if (encode_operations) {
    lease->maintenance.videoMaintenance1 = VK_TRUE;
    lease->maintenance.pNext = lease->features13.pNext;
    lease->features13.pNext = &lease->maintenance;
    int index = 0;
    while (index < hw->nb_qf && hw->qf[index].idx != static_cast<int>(encode)) ++index;
    if (index == hw->nb_qf) ++hw->nb_qf;
    auto& q = hw->qf[index];
    q.idx = static_cast<int>(encode);
    q.num = 1;
    q.flags = static_cast<VkQueueFlagBits>(q.flags | VK_QUEUE_VIDEO_ENCODE_BIT_KHR);
    q.video_caps = static_cast<VkVideoCodecOperationFlagBitsKHR>(q.video_caps | encode_operations);
  }
#if FF_API_VULKAN_FIXED_QUEUES
  hw->queue_family_index = hw->queue_family_comp_index =
      hw->queue_family_tx_index = graphics;
  hw->nb_graphics_queues = hw->nb_comp_queues = hw->nb_tx_queues = 1;
  hw->queue_family_decode_index = operations ? static_cast<int>(decode) : -1;
  hw->nb_decode_queues = operations ? 1 : 0;
  hw->queue_family_encode_index = encode_operations ? static_cast<int>(encode) : -1;
  hw->nb_encode_queues = encode_operations ? 1 : 0;
#endif
  return av_hwdevice_ctx_init(ref);
}
