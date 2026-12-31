#pragma once

#include <cstring>

namespace lumit_vk::av1 {
#ifdef VK_KHR_video_maintenance2
struct Dispatch {
  PFN_vkGetInstanceProcAddr instance;
  PFN_vkGetDeviceProcAddr device;
  PFN_vkCreateVideoSessionKHR create;
  PFN_vkCmdDecodeVideoKHR decode;
};

inline const Dispatch& calls(const Dispatch& init = {}) {
  static const Dispatch entry = init;
  return entry;
}

inline VKAPI_ATTR VkResult VKAPI_CALL create_session(
    VkDevice device, const VkVideoSessionCreateInfoKHR* info,
    const VkAllocationCallbacks* allocator, VkVideoSessionKHR* session) {
  if (info->pVideoProfile->videoCodecOperation == VK_VIDEO_CODEC_OPERATION_DECODE_AV1_BIT_KHR &&
      !(info->flags & VK_VIDEO_SESSION_CREATE_INLINE_SESSION_PARAMETERS_BIT_KHR))
    return VK_ERROR_VIDEO_PROFILE_OPERATION_NOT_SUPPORTED_KHR;
  return calls().create(device, info, allocator, session);
}

inline VKAPI_ATTR void VKAPI_CALL decode(VkCommandBuffer cmd, const VkVideoDecodeInfoKHR* info) {
  const auto* picture = static_cast<const VkVideoDecodeAV1PictureInfoKHR*>(info->pNext);
  if (picture && picture->sType == VK_STRUCTURE_TYPE_VIDEO_DECODE_AV1_PICTURE_INFO_KHR &&
      picture->tileCount >= 8 && !picture->pStdPictureInfo->flags.use_ref_frame_mvs) {
    const auto* params = static_cast<const VkVideoDecodeAV1InlineSessionParametersInfoKHR*>(
        picture->pNext);
    if (params && params->sType == VK_STRUCTURE_TYPE_VIDEO_DECODE_AV1_INLINE_SESSION_PARAMETERS_INFO_KHR &&
        params->pStdSequenceHeader && params->pStdSequenceHeader->flags.enable_ref_frame_mvs) {
      auto header = *params->pStdSequenceHeader;
      header.flags.enable_ref_frame_mvs = 0;
      auto local_params = *params;
      local_params.pStdSequenceHeader = &header;
      auto local_picture = *picture;
      local_picture.pNext = &local_params;
      auto local_info = *info;
      local_info.pNext = &local_picture;
      return calls().decode(cmd, &local_info);
    }
  }
  calls().decode(cmd, info);
}

inline PFN_vkVoidFunction resolve(const char* name, PFN_vkVoidFunction original) {
  if (!original) return nullptr;
  if (!std::strcmp(name, "vkCmdDecodeVideoKHR"))
    return reinterpret_cast<PFN_vkVoidFunction>(decode);
  if (!std::strcmp(name, "vkCreateVideoSessionKHR"))
    return reinterpret_cast<PFN_vkVoidFunction>(create_session);
  return original;
}

inline VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL device_proc(VkDevice device, const char* name) {
  return resolve(name, calls().device(device, name));
}

inline VKAPI_ATTR PFN_vkVoidFunction VKAPI_CALL instance_proc(VkInstance instance, const char* name) {
  if (!std::strcmp(name, "vkGetDeviceProcAddr"))
    return reinterpret_cast<PFN_vkVoidFunction>(device_proc);
  return resolve(name, calls().instance(instance, name));
}

inline bool attach(AVVulkanDeviceContext& hw) {
  auto get = hw.get_proc_addr;
  const Dispatch loader{
      get, reinterpret_cast<PFN_vkGetDeviceProcAddr>(get(hw.inst, "vkGetDeviceProcAddr")),
      reinterpret_cast<PFN_vkCreateVideoSessionKHR>(get(hw.inst, "vkCreateVideoSessionKHR")),
      reinterpret_cast<PFN_vkCmdDecodeVideoKHR>(get(hw.inst, "vkCmdDecodeVideoKHR"))};
  if (!loader.device || !loader.create || !loader.decode) return false;
  const auto& active = calls(loader);
  if (active.instance != get || active.device != loader.device ||
      active.create != loader.create || active.decode != loader.decode)
    return false;
  hw.get_proc_addr = instance_proc;
  return true;
}
#endif
}
