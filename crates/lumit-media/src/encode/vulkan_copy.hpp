// A compute filter can write an NV12 image with storage usage. Video Encode
// profiles can require different image creation flags on the same adapter.
// Copy on the GPU into the exact pool used to open the encoder.
#pragma once

struct EncodeProfile {
  VkVideoEncodeH264ProfileInfoKHR avc{
      VK_STRUCTURE_TYPE_VIDEO_ENCODE_H264_PROFILE_INFO_KHR};
  VkVideoEncodeH265ProfileInfoKHR hevc{
      VK_STRUCTURE_TYPE_VIDEO_ENCODE_H265_PROFILE_INFO_KHR};
  VkVideoProfileInfoKHR profile{VK_STRUCTURE_TYPE_VIDEO_PROFILE_INFO_KHR};
  VkVideoProfileListInfoKHR list{VK_STRUCTURE_TYPE_VIDEO_PROFILE_LIST_INFO_KHR};
  explicit EncodeProfile(bool h265) {
    avc.stdProfileIdc = STD_VIDEO_H264_PROFILE_IDC_HIGH;
    hevc.stdProfileIdc = STD_VIDEO_H265_PROFILE_IDC_MAIN;
    profile.videoCodecOperation =
        h265 ? VK_VIDEO_CODEC_OPERATION_ENCODE_H265_BIT_KHR
             : VK_VIDEO_CODEC_OPERATION_ENCODE_H264_BIT_KHR;
    profile.pNext = h265 ? static_cast<void*>(&hevc) : static_cast<void*>(&avc);
    profile.chromaSubsampling = VK_VIDEO_CHROMA_SUBSAMPLING_420_BIT_KHR;
    profile.lumaBitDepth = profile.chromaBitDepth =
        VK_VIDEO_COMPONENT_BIT_DEPTH_8_BIT_KHR;
    list.profileCount = 1;
    list.pProfiles = &profile;
  }
};

class EncodePictures {
 public:
  AVBufferRef* pool{};
  ~EncodePictures() {
    if (device_) {
      vkDestroyFence(device_, fence_, nullptr);
      vkDestroyCommandPool(device_, commands_, nullptr);
    }
    av_buffer_unref(&pool);
  }
  void init(AVBufferRef* device, int w, int h, bool hevc) {
    pool = av_hwframe_ctx_alloc(device);
    if (!pool) throw std::bad_alloc();
    auto* frames = reinterpret_cast<AVHWFramesContext*>(pool->data);
    auto* vk = static_cast<AVVulkanFramesContext*>(frames->hwctx);
    host_ = frames->device_ctx;
    hw_ = static_cast<AVVulkanDeviceContext*>(host_->hwctx);
    device_ = hw_->act_dev;
    frames->format = AV_PIX_FMT_VULKAN;
    frames->sw_format = AV_PIX_FMT_NV12;
    frames->width = w;
    frames->height = h;
    auto* profile = new EncodeProfile(hevc);
    frames->user_opaque = profile;
    frames->free = [](AVHWFramesContext* f) {
      delete static_cast<EncodeProfile*>(f->user_opaque);
    };
    vk->format[0] = VK_FORMAT_G8_B8R8_2PLANE_420_UNORM;
    vk->usage = static_cast<VkImageUsageFlagBits>(
        VK_IMAGE_USAGE_VIDEO_ENCODE_SRC_BIT_KHR |
        VK_IMAGE_USAGE_TRANSFER_DST_BIT);
    vk->create_pnext = &profile->list;
    require(av_hwframe_ctx_init(pool),
            "initialize Vulkan encoder picture pool");
    // A stock SDK may add generic image usage flags which the actual video
    // profile forbids. Decline that route before it gets near a submission.
    auto query =
        reinterpret_cast<PFN_vkGetPhysicalDeviceVideoFormatPropertiesKHR>(
            hw_->get_proc_addr(hw_->inst,
                               "vkGetPhysicalDeviceVideoFormatPropertiesKHR"));
    if (!query)
      throw std::runtime_error("Vulkan video format query unavailable");
    VkPhysicalDeviceVideoFormatInfoKHR request{
        VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VIDEO_FORMAT_INFO_KHR};
    request.pNext = &profile->list;
    request.imageUsage = VK_IMAGE_USAGE_VIDEO_ENCODE_SRC_BIT_KHR |
                         VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    uint32_t count = 0;
    check(query(hw_->phys_dev, &request, &count, nullptr),
          "query encode formats");
    std::vector<VkVideoFormatPropertiesKHR> formats(count);
    for (auto& f : formats)
      f.sType = VK_STRUCTURE_TYPE_VIDEO_FORMAT_PROPERTIES_KHR;
    check(query(hw_->phys_dev, &request, &count, formats.data()),
          "read encode formats");
    bool valid = false;
    for (const auto& f : formats) {
      if (f.format == vk->format[0] && f.imageType == VK_IMAGE_TYPE_2D &&
          f.imageTiling == vk->tiling && !(vk->usage & ~f.imageUsageFlags) &&
          !(vk->img_flags &
            ~(f.imageCreateFlags |
              VK_IMAGE_CREATE_VIDEO_PROFILE_INDEPENDENT_BIT_KHR)))
        valid = true;
    }
    if (!valid)
      throw std::runtime_error(
          "FFmpeg image pool is incompatible with the Vulkan encode profile");
    for (int i = 0; i < hw_->nb_qf; ++i) {
      if (hw_->qf[i].flags & VK_QUEUE_GRAPHICS_BIT) {
        family_ = hw_->qf[i].idx;
        break;
      }
    }
    if (family_ == UINT32_MAX)
      throw std::runtime_error("no graphics queue for encoder transfer");
    VkDeviceQueueInfo2 qi{VK_STRUCTURE_TYPE_DEVICE_QUEUE_INFO_2};
    qi.queueFamilyIndex = family_;
#if LIBAVUTIL_VERSION_INT >= AV_VERSION_INT(60, 32, 100)
    qi.flags = hw_->queue_flags;
#endif
    vkGetDeviceQueue2(device_, &qi, &queue_);
    VkCommandPoolCreateInfo cp{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
    cp.queueFamilyIndex = family_;
    cp.flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
    check(vkCreateCommandPool(device_, &cp, nullptr, &commands_),
          "create encoder copy command pool");
    VkCommandBufferAllocateInfo alloc{
        VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};
    alloc.commandPool = commands_;
    alloc.commandBufferCount = 1;
    check(vkAllocateCommandBuffers(device_, &alloc, &cmd_),
          "allocate encoder copy command");
    VkFenceCreateInfo fence{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
    check(vkCreateFence(device_, &fence, nullptr, &fence_),
          "create encoder copy fence");
  }

  void copy(AVFrame* src, AVFrame* dest) {
    require(av_hwframe_get_buffer(pool, dest, 0), "allocate encode image");
    require(av_frame_copy_props(dest, src), "copy encode metadata");
    Locked input(src), output(dest);
    if (input.pool->device_ctx != host_ ||
        input.vk->format[0] != VK_FORMAT_G8_B8R8_2PLANE_420_UNORM ||
        input.frame->img[1] || output.frame->img[1])
      throw std::runtime_error("incompatible NV12 transfer planes");
    std::array<AVVkFrame*, 2> frames{input.frame, output.frame};
    VkImageMemoryBarrier barriers[2]{};
    VkSemaphore sem[2]{};
    uint64_t wait[2]{}, signal[2]{};
    // Both waits must cover the layout transitions themselves. The filter
    // can finish in a render pass and a recycled destination may have been
    // used on the video queue.
    VkPipelineStageFlags stages[2]{VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                                   VK_PIPELINE_STAGE_ALL_COMMANDS_BIT};
    for (size_t i = 0; i < frames.size(); ++i) {
      auto* f = frames[i];
      if (f->queue_family[0] != VK_QUEUE_FAMILY_IGNORED &&
          f->queue_family[0] != family_)
        throw std::runtime_error("encoder transfer queue ownership differs");
      auto& b = barriers[i];
      b.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER;
      if (f->layout[0] != VK_IMAGE_LAYOUT_UNDEFINED)
        b.srcAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT;
      b.dstAccessMask =
          i ? VK_ACCESS_TRANSFER_WRITE_BIT : VK_ACCESS_TRANSFER_READ_BIT;
      b.oldLayout = f->layout[0];
      b.newLayout = i ? VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL
                      : VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL;
      b.srcQueueFamilyIndex = b.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
      b.image = f->img[0];
      b.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
      sem[i] = f->sem[0];
      wait[i] = f->sem_value[0];
      signal[i] = wait[i] + 1;
    }
    check(vkResetCommandBuffer(cmd_, 0), "reset encoder copy command");
    VkCommandBufferBeginInfo begin{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
    begin.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    check(vkBeginCommandBuffer(cmd_, &begin), "begin encoder copy");
    vkCmdPipelineBarrier(cmd_, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT,
                         VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, nullptr, 0,
                         nullptr, 2, barriers);
    VkImageCopy regions[2]{};
    for (unsigned i = 0; i < 2; ++i) {
      regions[i].srcSubresource = regions[i].dstSubresource = {
          static_cast<VkImageAspectFlags>(i ? VK_IMAGE_ASPECT_PLANE_1_BIT
                                            : VK_IMAGE_ASPECT_PLANE_0_BIT),
          0, 0, 1};
      const uint32_t subsample = 1u << i;
      regions[i].extent = {(src->width + subsample - 1) / subsample,
                           (src->height + subsample - 1) / subsample, 1};
    }
    vkCmdCopyImage(cmd_, input.frame->img[0], barriers[0].newLayout,
                   output.frame->img[0], barriers[1].newLayout, 2, regions);
    check(vkEndCommandBuffer(cmd_), "end encoder copy");
    VkTimelineSemaphoreSubmitInfo timeline{
        VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO};
    timeline.waitSemaphoreValueCount = timeline.signalSemaphoreValueCount = 2;
    timeline.pWaitSemaphoreValues = wait;
    timeline.pSignalSemaphoreValues = signal;
    VkSubmitInfo submit{VK_STRUCTURE_TYPE_SUBMIT_INFO};
    submit.pNext = &timeline;
    submit.waitSemaphoreCount = submit.signalSemaphoreCount = 2;
    submit.pWaitSemaphores = submit.pSignalSemaphores = sem;
    submit.pWaitDstStageMask = stages;
    submit.commandBufferCount = 1;
    submit.pCommandBuffers = &cmd_;
    check(vkResetFences(device_, 1, &fence_), "reset encoder copy fence");
#if FF_API_VULKAN_SYNC_QUEUES
    hw_->lock_queue(host_, family_, 0);
#endif
    auto result = vkQueueSubmit(queue_, 1, &submit, fence_);
#if FF_API_VULKAN_SYNC_QUEUES
    hw_->unlock_queue(host_, family_, 0);
#endif
    check(result, "submit encoder copy");
    for (size_t i = 0; i < frames.size(); ++i) {
      frames[i]->layout[0] = barriers[i].newLayout;
      frames[i]->sem_value[0] = signal[i];
      frames[i]->access[0] =
          i ? VK_ACCESS_TRANSFER_WRITE_BIT : VK_ACCESS_TRANSFER_READ_BIT;
    }
    // Only the writer waits. Its caller is already rendering the next picture.
    check(vkWaitForFences(device_, 1, &fence_, VK_TRUE, UINT64_MAX),
          "finish encoder copy");
  }

 private:
  struct Locked {
    AVHWFramesContext* pool;
    AVVulkanFramesContext* vk;
    AVVkFrame* frame;
    explicit Locked(AVFrame* f)
        : pool(reinterpret_cast<AVHWFramesContext*>(f->hw_frames_ctx->data)),
          vk(static_cast<AVVulkanFramesContext*>(pool->hwctx)),
          frame(reinterpret_cast<AVVkFrame*>(f->data[0])) {
      vk->lock_frame(pool, frame);
    }
    ~Locked() { vk->unlock_frame(pool, frame); }
  };
  static void check(VkResult r, const char* stage) {
    if (r != VK_SUCCESS)
      throw std::runtime_error(std::string(stage) + ": " + std::to_string(r));
  }
  AVHWDeviceContext* host_{};
  AVVulkanDeviceContext* hw_{};
  VkDevice device_{};
  VkQueue queue_{};
  uint32_t family_{UINT32_MAX};
  VkCommandPool commands_{};
  VkCommandBuffer cmd_{};
  VkFence fence_{};
};
