// The FFmpeg headers for the linked library define AVVkFrame. Its layout is
// intentionally not part of FFmpeg's ABI, so do not replicate it in Rust.
extern "C" {
#include <libavutil/frame.h>
#include <libavutil/pixdesc.h>
#include <libavutil/hwcontext_vulkan.h>
}
#include "calls.hpp"
#include <array>
#include <cstdio>
#include <memory>
#include <stdexcept>
#include <string>

namespace {
constexpr uint32_t shader[] = {
#include "convert.spv.inc"
};
constexpr uint32_t deep_shader[] = {
#include "convert_deep.spv.inc"
};
void check(VkResult result, const char* operation) {
  if (result != VK_SUCCESS)
    throw std::runtime_error(std::string(operation) + " failed (" +
                             std::to_string(result) + ")");
}
AVHWFramesContext* pool(const AVFrame* frame) {
  return reinterpret_cast<AVHWFramesContext*>(frame->hw_frames_ctx->data);
}
AVVkFrame* image(const AVFrame* frame) {
  return reinterpret_cast<AVVkFrame*>(frame->data[0]);
}
struct FrameLock {
  AVHWFramesContext* frames;
  AVVulkanFramesContext* vk;
  AVVkFrame* surface;
  explicit FrameLock(AVFrame* frame)
      : frames(pool(frame)),
        vk(static_cast<AVVulkanFramesContext*>(frames->hwctx)),
        surface(image(frame)) {
    vk->lock_frame(frames, surface);
  }
  ~FrameLock() { vk->unlock_frame(frames, surface); }
};

struct Slot {
  VkCommandBuffer command{};
  VkDescriptorSet set{};
  VkFence fence{};
  std::array<VkImageView, 5> views{};
  AVFrame* input{};
  AVFrame* output{};
  bool submitted{};
};

class Converter {
 public:
  void Init(AVBufferRef* device_ref) {
    device_ref_ = av_buffer_ref(device_ref);
    if (!device_ref_) throw std::bad_alloc();
    ff_device_ = reinterpret_cast<AVHWDeviceContext*>(device_ref_->data);
    hw_ = static_cast<AVVulkanDeviceContext*>(ff_device_->hwctx);
    if (!find_calls(hw_->inst, hw_->get_proc_addr))
      throw std::runtime_error("Vulkan device entry points unavailable");
    device_ = hw_->act_dev;
    for (int i = 0; i < hw_->nb_qf; ++i) {
      if (hw_->qf[i].flags & VK_QUEUE_COMPUTE_BIT) {
        family_ = hw_->qf[i].idx;
        break;
      }
    }
    if (family_ == UINT32_MAX)
      throw std::runtime_error("Vulkan device has no enabled compute queue");
    VkDeviceQueueInfo2 queue_info{VK_STRUCTURE_TYPE_DEVICE_QUEUE_INFO_2};
    queue_info.queueFamilyIndex = family_;
#if LIBAVUTIL_VERSION_INT >= AV_VERSION_INT(60, 32, 100)
    // FFmpeg-owned devices may create internally synchronized queues. Vulkan
    // requires the retrieval flags to match the flags used at device creation.
    queue_info.flags = hw_->queue_flags;
#endif
    vkGetDeviceQueue2(device_, &queue_info, &queue_);
    if (!queue_) throw std::runtime_error("get FFmpeg compute queue");
    VkSamplerCreateInfo sampler{VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO};
    sampler.addressModeU = sampler.addressModeV = sampler.addressModeW =
        VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    check(vkCreateSampler(device_, &sampler, nullptr, &sampler_),
          "create plane sampler");
    VkDescriptorSetLayoutBinding bindings[5]{};
    for (uint32_t i = 0; i < 5; ++i) {
      bindings[i].binding = i;
      bindings[i].descriptorCount = 1;
      bindings[i].stageFlags = VK_SHADER_STAGE_COMPUTE_BIT;
      bindings[i].descriptorType =
          i != 2 ? VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER
                : VK_DESCRIPTOR_TYPE_STORAGE_IMAGE;
    }
    VkDescriptorSetLayoutCreateInfo layout{
        VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};
    layout.bindingCount = 5;
    layout.pBindings = bindings;
    check(vkCreateDescriptorSetLayout(device_, &layout, nullptr, &set_layout_),
          "create descriptor layout");
    VkPushConstantRange matrix{VK_SHADER_STAGE_COMPUTE_BIT, 0,
                               16 * sizeof(int32_t)};
    VkPipelineLayoutCreateInfo pipeline_layout{
        VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO};
    pipeline_layout.setLayoutCount = 1;
    pipeline_layout.pSetLayouts = &set_layout_;
    pipeline_layout.pushConstantRangeCount = 1;
    pipeline_layout.pPushConstantRanges = &matrix;
    check(vkCreatePipelineLayout(device_, &pipeline_layout, nullptr, &layout_),
          "create pipeline layout");
    VkCommandPoolCreateInfo commands{
        VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
    commands.queueFamilyIndex = family_;
    commands.flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
    check(vkCreateCommandPool(device_, &commands, nullptr, &commands_),
          "create command pool");
    uint32_t capacity = static_cast<uint32_t>(slots_.size());
    VkDescriptorPoolSize sizes[] = {
        {VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, capacity * 4},
        {VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, capacity}};
    VkDescriptorPoolCreateInfo descriptors{
        VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO};
    descriptors.maxSets = capacity;
    descriptors.poolSizeCount = 2;
    descriptors.pPoolSizes = sizes;
    check(vkCreateDescriptorPool(device_, &descriptors, nullptr, &descriptors_),
          "create descriptor pool");
    for (auto& slot : slots_) {
      VkCommandBufferAllocateInfo alloc{
          VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};
      alloc.commandPool = commands_;
      alloc.commandBufferCount = 1;
      check(vkAllocateCommandBuffers(device_, &alloc, &slot.command),
            "allocate colour command");
      VkDescriptorSetAllocateInfo set{
          VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO};
      set.descriptorPool = descriptors_;
      set.descriptorSetCount = 1;
      set.pSetLayouts = &set_layout_;
      check(vkAllocateDescriptorSets(device_, &set, &slot.set),
            "allocate colour descriptor");
      VkFenceCreateInfo fence{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
      check(vkCreateFence(device_, &fence, nullptr, &slot.fence),
            "allocate colour fence");
    }
  }
  ~Converter() {
    if (device_) {
      for (auto& slot : slots_) {
        if (slot.submitted)
          vkWaitForFences(device_, 1, &slot.fence, VK_TRUE, UINT64_MAX);
        Clear(slot);
        vkDestroyFence(device_, slot.fence, nullptr);
      }
      vkDestroyCommandPool(device_, commands_, nullptr);
      vkDestroyDescriptorPool(device_, descriptors_, nullptr);
      for (auto pipeline : pipelines_) vkDestroyPipeline(device_, pipeline, nullptr);
      vkDestroyPipelineLayout(device_, layout_, nullptr);
      vkDestroyDescriptorSetLayout(device_, set_layout_, nullptr);
      vkDestroySampler(device_, sampler_, nullptr);
    }
    av_buffer_unref(&output_pool_);
    av_buffer_unref(&device_ref_);
  }

  uint64_t Convert(AVFrame* input, AVFrame* output, const int32_t* matrix,
                   int width, int height, bool keep_depth) {
    auto* source = pool(input);
    const auto* fmt = av_pix_fmt_desc_get(source->sw_format);
    if (!fmt || source->device_ctx != ff_device_)
      throw std::runtime_error("Vulkan image belongs to a different device");
    const bool packed_rgb = source->sw_format == AV_PIX_FMT_X2BGR10LE ||
                            source->sw_format == AV_PIX_FMT_X2RGB10LE;
    const bool gbr = (fmt->flags & AV_PIX_FMT_FLAG_RGB) && fmt->nb_components >= 3 &&
                     fmt->comp[0].plane == 2 && fmt->comp[1].plane == 0 &&
                     fmt->comp[2].plane == 1;
    const bool yuv = !(fmt->flags & AV_PIX_FMT_FLAG_RGB) && fmt->nb_components >= 3 &&
                     fmt->comp[0].plane == 0 && fmt->comp[1].plane == 1 &&
                     fmt->comp[1].offset == 0;
    if (!packed_rgb && (!(fmt->flags & AV_PIX_FMT_FLAG_PLANAR) ||
        (fmt->flags & AV_PIX_FMT_FLAG_BE) || (!gbr && !yuv)))
      throw std::runtime_error(std::string("unsupported Vulkan pixel format: ") + fmt->name);
    const bool planar = gbr || (yuv && fmt->comp[2].plane == 2);
    const bool alpha = fmt->nb_components == 4;
    const unsigned plane_count = av_pix_fmt_count_planes(source->sw_format);
    const bool separate = image(input)->img[1] != VK_NULL_HANDLE;
    if ((alpha && (!planar || !separate || fmt->comp[3].plane != 3)) ||
        plane_count < 1 || plane_count > 4)
      throw std::runtime_error("unsupported Vulkan image layout");
    if (input->crop_left || input->crop_top || input->crop_right ||
        input->crop_bottom)
      throw std::runtime_error("Vulkan input needs cropping");
    const bool wide = fmt->comp[0].depth > 8;
    const bool deep = wide && keep_depth;
    auto pipeline = Pipeline(deep);
    AllocateOutput(width, height, deep, output);
    if (av_frame_copy_props(output, input) < 0) throw std::bad_alloc();
    output->color_range = AVCOL_RANGE_JPEG;
    output->colorspace = AVCOL_SPC_RGB;
    output->chroma_location = AVCHROMA_LOC_UNSPECIFIED;
    auto& slot = slots_[next_];
    if (slot.submitted)
      check(vkWaitForFences(device_, 1, &slot.fence, VK_TRUE, UINT64_MAX),
            "wait for reusable colour resources");
    Clear(slot);
    slot.input = av_frame_clone(input);
    slot.output = av_frame_clone(output);
    if (!slot.input || !slot.output) throw std::bad_alloc();
    const auto single = wide ? VK_FORMAT_R16_UINT : VK_FORMAT_R8_UINT;
    const auto pair = wide ? VK_FORMAT_R16G16_UINT : VK_FORMAT_R8G8_UINT;
    const VkImageAspectFlags aspects[] = {VK_IMAGE_ASPECT_PLANE_0_BIT,
        VK_IMAGE_ASPECT_PLANE_1_BIT, VK_IMAGE_ASPECT_PLANE_2_BIT};
    auto plane_view = [&](unsigned plane, VkFormat format) {
      auto vk_image = image(input)->img[separate ? plane : 0];
      if (!vk_image) throw std::runtime_error("missing Vulkan plane");
      return View(vk_image, format, separate ? VK_IMAGE_ASPECT_COLOR_BIT : aspects[plane]);
    };
    if (packed_rgb) {
      auto format = source->sw_format == AV_PIX_FMT_X2BGR10LE
          ? VK_FORMAT_A2B10G10R10_UINT_PACK32 : VK_FORMAT_A2R10G10B10_UINT_PACK32;
      slot.views[0] = View(image(input)->img[0], format, VK_IMAGE_ASPECT_COLOR_BIT);
    } else {
      slot.views[0] = plane_view(0, single);
      slot.views[1] = plane_view(1, planar ? single : pair);
    }
    if (planar) slot.views[3] = plane_view(2, single);
    if (alpha) slot.views[4] = plane_view(3, single);
    slot.views[2] = View(image(output)->img[0],
                         deep ? VK_FORMAT_R16G16B16A16_SFLOAT : VK_FORMAT_R8G8B8A8_UNORM,
                         VK_IMAGE_ASPECT_COLOR_BIT, VK_IMAGE_USAGE_STORAGE_BIT);
    VkDescriptorImageInfo infos[5]{};
    VkWriteDescriptorSet writes[5]{};
    for (uint32_t i = 0; i < 5; ++i) {
      infos[i] = {i != 2 ? sampler_ : VK_NULL_HANDLE, slot.views[i] ? slot.views[i] : slot.views[0],
                  VK_IMAGE_LAYOUT_GENERAL};
      writes[i] = {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET};
      writes[i].dstSet = slot.set;
      writes[i].dstBinding = i;
      writes[i].descriptorCount = 1;
      writes[i].descriptorType = i != 2
                                     ? VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER
                                     : VK_DESCRIPTOR_TYPE_STORAGE_IMAGE;
      writes[i].pImageInfo = &infos[i];
    }
    vkUpdateDescriptorSets(device_, 5, writes, 0, nullptr);
    check(vkResetCommandBuffer(slot.command, 0), "reset colour command");
    VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    begin.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    check(vkBeginCommandBuffer(slot.command, &begin), "begin colour command");
    FrameLock read(input);
    FrameLock write(output);
    // Both frames are retained until the submission completes. While locked,
    // take the current layouts/semaphore values and publish the next values.
    const unsigned planes = separate ? plane_count : 1;
    const unsigned count = planes + 1;
    VkSemaphore semaphores[5]{};
    uint64_t wait_values[5]{}, signal_values[5]{};
    VkPipelineStageFlags stages[5]{};
    VkImageMemoryBarrier barriers[5]{};
    for (unsigned i = 0; i < count; ++i) {
      auto* frame = i < planes ? read.surface : write.surface;
      auto k = i < planes ? i : 0;
      if (frame->queue_family[k] != VK_QUEUE_FAMILY_IGNORED &&
          frame->queue_family[k] != family_)
        throw std::runtime_error(
            "exclusive image belongs to a different queue family");
      semaphores[i] = frame->sem[k];
      wait_values[i] = frame->sem_value[k];
      signal_values[i] = wait_values[i] + 1;
      stages[i] = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
      auto& barrier = barriers[i];
      barrier = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
      // The timeline wait makes producer writes available across queues.
      barrier.dstAccessMask =
          i < planes ? VK_ACCESS_SHADER_READ_BIT : VK_ACCESS_SHADER_WRITE_BIT;
      barrier.oldLayout = frame->layout[k];
      barrier.newLayout = VK_IMAGE_LAYOUT_GENERAL;
      barrier.srcQueueFamilyIndex = barrier.dstQueueFamilyIndex =
          VK_QUEUE_FAMILY_IGNORED;
      barrier.image = frame->img[k];
      barrier.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
    }
    vkCmdPipelineBarrier(slot.command, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
                         VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, 0, 0, nullptr, 0,
                         nullptr, count, barriers);
    vkCmdBindPipeline(slot.command, VK_PIPELINE_BIND_POINT_COMPUTE, pipeline);
    vkCmdBindDescriptorSets(slot.command, VK_PIPELINE_BIND_POINT_COMPUTE,
                            layout_, 0, 1, &slot.set, 0, nullptr);
    vkCmdPushConstants(slot.command, layout_, VK_SHADER_STAGE_COMPUTE_BIT, 0,
                       8 * sizeof(int32_t), matrix);
    const int32_t extents[] = {input->width, input->height, width, height,
        fmt->log2_chroma_w, fmt->log2_chroma_h,
        wide ? 12 - fmt->comp[0].depth - fmt->comp[0].shift : 0,
        (planar ? 1 : 0) | (alpha ? 2 : 0) | (gbr ? 4 : 0) | (packed_rgb ? 8 : 0)};
    vkCmdPushConstants(slot.command, layout_, VK_SHADER_STAGE_COMPUTE_BIT,
                       8 * sizeof(int32_t), sizeof(extents), extents);
    const bool reduce = input->width / width >= 16 && input->height / height >= 16;
    vkCmdDispatch(slot.command, reduce ? width : (width + 15) / 16,
                  reduce ? height : (height + 15) / 16, 1);
    // A reference picture may go straight back into the decoder's DPB.
    // Restore its layout and release the output writes before signaling.
    for (unsigned i = 0; i < count; ++i) {
      auto& barrier = barriers[i];
      barrier.srcAccessMask = barrier.dstAccessMask;
      barrier.dstAccessMask = 0;
      barrier.newLayout = i < planes ? read.surface->layout[i]
                                     : VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
      barrier.oldLayout = VK_IMAGE_LAYOUT_GENERAL;
    }
    vkCmdPipelineBarrier(slot.command, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
                         VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, nullptr, 0,
                         nullptr, count, barriers);
    check(vkEndCommandBuffer(slot.command), "end colour command");
    VkTimelineSemaphoreSubmitInfo timeline{
        VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO};
    timeline.waitSemaphoreValueCount = timeline.signalSemaphoreValueCount =
        count;
    timeline.pWaitSemaphoreValues = wait_values;
    timeline.pSignalSemaphoreValues = signal_values;
    VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO};
    submit.pNext = &timeline;
    submit.waitSemaphoreCount = submit.signalSemaphoreCount = count;
    submit.pWaitSemaphores = submit.pSignalSemaphores = semaphores;
    submit.pWaitDstStageMask = stages;
    submit.commandBufferCount = 1;
    submit.pCommandBuffers = &slot.command;
    check(vkResetFences(device_, 1, &slot.fence), "reset colour fence");
#if FF_API_VULKAN_SYNC_QUEUES
    hw_->lock_queue(ff_device_, family_, 0);
#endif
    auto result = vkQueueSubmit(queue_, 1, &submit, slot.fence);
#if FF_API_VULKAN_SYNC_QUEUES
    hw_->unlock_queue(ff_device_, family_, 0);
#endif
    check(result, "submit colour command");
    slot.submitted = true;
    for (unsigned i = 0; i < count; ++i) {
      auto* frame = i < planes ? read.surface : write.surface;
      auto k = i < planes ? i : 0;
      frame->layout[k] = barriers[i].newLayout;
      // Future users may run on transfer-only queues. The timeline signal
      // and the release above make the completed access available there.
      frame->access[k] = static_cast<VkAccessFlagBits>(0);
      frame->sem_value[k] = signal_values[i];
    }
    next_ = (next_ + 1) % slots_.size();
    uint64_t bytes = 0;
    for (unsigned i = 0; i < AV_NUM_DATA_POINTERS; ++i) {
      if (read.surface->mem[i] != VK_NULL_HANDLE) bytes += read.surface->size[i];
    }
    return bytes;
  }

 private:
  void Clear(Slot& slot) {
    for (auto& view : slot.views) {
      vkDestroyImageView(device_, view, nullptr);
      view = VK_NULL_HANDLE;
    }
    av_frame_free(&slot.input);
    av_frame_free(&slot.output);
    slot.submitted = false;
  }
  VkPipeline Pipeline(bool deep) {
    auto& kept = pipelines_[deep];
    if (kept) return kept;
    VkShaderModuleCreateInfo module{
        VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO};
    module.codeSize = deep ? sizeof(deep_shader) : sizeof(shader);
    module.pCode = deep ? deep_shader : shader;
    VkShaderModule shader_module{};
    check(vkCreateShaderModule(device_, &module, nullptr, &shader_module),
          "create colour shader");
    VkComputePipelineCreateInfo pipeline{
        VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO};
    pipeline.layout = layout_;
    pipeline.stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO};
    pipeline.stage.stage = VK_SHADER_STAGE_COMPUTE_BIT;
    pipeline.stage.module = shader_module;
    pipeline.stage.pName = "main";
    auto result = vkCreateComputePipelines(device_, VK_NULL_HANDLE, 1,
                                           &pipeline, nullptr, &kept);
    vkDestroyShaderModule(device_, shader_module, nullptr);
    check(result, "create colour pipeline");
    return kept;
  }
  void AllocateOutput(int width, int height, bool deep, AVFrame* output) {
    if (!output_pool_ || width_ != width || height_ != height || deep_ != deep) {
      auto* ref = av_hwframe_ctx_alloc(device_ref_);
      if (!ref) throw std::bad_alloc();
      auto* frames = reinterpret_cast<AVHWFramesContext*>(ref->data);
      frames->format = AV_PIX_FMT_VULKAN;
      frames->sw_format = deep ? AV_PIX_FMT_RGBAF16 : AV_PIX_FMT_RGBA;
      frames->width = width;
      frames->height = height;
      auto* props = static_cast<AVVulkanFramesContext*>(frames->hwctx);
      props->usage = static_cast<VkImageUsageFlagBits>(
          VK_IMAGE_USAGE_STORAGE_BIT | VK_IMAGE_USAGE_SAMPLED_BIT |
          VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT);
      if (av_hwframe_ctx_init(ref) < 0) {
        av_buffer_unref(&ref);
        throw std::runtime_error("initialize Vulkan RGBA image pool");
      }
      av_buffer_unref(&output_pool_);
      output_pool_ = ref;
      width_ = width;
      height_ = height;
      deep_ = deep;
    }
    if (av_hwframe_get_buffer(output_pool_, output, 0) < 0)
      throw std::runtime_error("allocate Vulkan RGBA image");
  }
  VkImageView View(VkImage image, VkFormat format, VkImageAspectFlags aspect,
                   VkImageUsageFlags used = VK_IMAGE_USAGE_SAMPLED_BIT) {
    VkImageViewCreateInfo info{VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO};
    info.image = image;
    info.viewType = VK_IMAGE_VIEW_TYPE_2D;
    info.format = format;
    info.subresourceRange = {aspect, 0, 1, 0, 1};
    VkImageViewUsageCreateInfo usage{
        VK_STRUCTURE_TYPE_IMAGE_VIEW_USAGE_CREATE_INFO};
    usage.usage = used;
    info.pNext = &usage;
    VkImageView view{};
    check(vkCreateImageView(device_, &info, nullptr, &view),
          "create video plane view");
    return view;
  }
  AVBufferRef* device_ref_{};
  AVBufferRef* output_pool_{};
  AVHWDeviceContext* ff_device_{};
  AVVulkanDeviceContext* hw_{};
  VkDevice device_{};
  VkQueue queue_{};
  uint32_t family_{UINT32_MAX};
  VkSampler sampler_{};
  VkDescriptorSetLayout set_layout_{};
  VkPipelineLayout layout_{};
  std::array<VkPipeline, 2> pipelines_{};
  VkCommandPool commands_{};
  VkDescriptorPool descriptors_{};
  std::array<Slot, 3> slots_{};
  size_t next_{};
  int width_{}, height_{};
  bool deep_{};
};
}  // namespace

extern "C" void* lumit_vk_colour_create(AVBufferRef* device, char* error,
                                        size_t capacity) {
  try {
    auto converter = std::make_unique<Converter>();
    converter->Init(device);
    return converter.release();
  } catch (const std::exception& e) {
    std::snprintf(error, capacity, "%s", e.what());
    return nullptr;
  }
}
extern "C" int lumit_vk_colour_frame(void* converter, AVFrame* input,
                                     AVFrame* output, const int32_t* matrix,
                                     int width, int height, int keep_depth,
                                     uint64_t* input_bytes,
                                     char* error, size_t capacity) {
  if (!input_bytes) return AVERROR(EINVAL);
  try {
    *input_bytes =
        static_cast<Converter*>(converter)->Convert(input, output, matrix, width,
                                                    height, keep_depth != 0);
    return 0;
  } catch (const std::exception& e) {
    std::snprintf(error, capacity, "%s", e.what());
    return -1;
  }
}
extern "C" void lumit_vk_colour_drop(void* converter) {
  delete static_cast<Converter*>(converter);
}

// Reserve the timeline value that returns an immutable sampled image to its
// pool. Concurrent pool users wait for that value even if they hold a clone.
extern "C" int lumit_vk_sample_acquire(AVFrame* frame, VkDevice consumer,
                                       uint32_t family, VkImage* texture,
                                       VkSemaphore* timeline, uint64_t* ready) {
  if (!frame || frame->format != AV_PIX_FMT_VULKAN || !frame->hw_frames_ctx ||
      !frame->data[0])
    return AVERROR(EINVAL);
  auto* context = pool(frame);
  auto* hw = static_cast<AVVulkanDeviceContext*>(context->device_ctx->hwctx);
  if (hw->act_dev != consumer || (context->sw_format != AV_PIX_FMT_RGBA &&
                                  context->sw_format != AV_PIX_FMT_RGBAF16))
    return AVERROR(EINVAL);
  FrameLock lock(frame);
  auto* surface = lock.surface;
  if (surface->img[1] ||
      surface->layout[0] != VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL ||
      (surface->queue_family[0] != VK_QUEUE_FAMILY_IGNORED &&
       surface->queue_family[0] != family))
    return AVERROR(EINVAL);
  *texture = surface->img[0];
  *timeline = surface->sem[0];
  *ready = surface->sem_value[0]++;
  return 0;
}

extern "C" void lumit_vk_sample_release(AVFrame* frame, VkSemaphore timeline,
                                        uint64_t ready) {
  auto* device =
      static_cast<AVVulkanDeviceContext*>(pool(frame)->device_ctx->hwctx);
  VkSemaphoreWaitInfo wait{VK_STRUCTURE_TYPE_SEMAPHORE_WAIT_INFO};
  wait.semaphoreCount = 1;
  wait.pSemaphores = &timeline;
  wait.pValues = &ready;
  // The consumer may have dropped the image before ever submitting it.
  if (vkWaitSemaphores(device->act_dev, &wait, UINT64_MAX) == VK_SUCCESS) {
    VkSemaphoreSignalInfo signal{VK_STRUCTURE_TYPE_SEMAPHORE_SIGNAL_INFO};
    signal.semaphore = timeline;
    signal.value = ready + 1;
    vkSignalSemaphore(device->act_dev, &signal);
  }
}
