// A renderer-owned RGBA Vulkan image is the buffer source. The filter keeps
// conversion, chroma subsampling and the encoder input on the same device.
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/hwcontext_vulkan.h>
}
#include "../decode/vulkan/calls.hpp"
#include <array>
#include <cstdio>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
void require(int result, const char* operation) {
  if (result >= 0) return;
  char reason[AV_ERROR_MAX_STRING_SIZE]{};
  av_strerror(result, reason, sizeof(reason));
  throw std::runtime_error(std::string(operation) + ": " + reason);
}
#include "vulkan_copy.hpp"
struct ExportFrames {
  EncodePictures delivery;
  AVFrame* filtered{};
  AVBufferRef* pool{};
  AVFilterGraph* graph{};
  AVFilterContext *source{}, *sink{};
  ~ExportFrames() {
    av_frame_free(&filtered);
    avfilter_graph_free(&graph);
    av_buffer_unref(&pool);
  }
  void init(AVBufferRef* device, int w, int h, AVRational fps, bool hevc) {
    delivery.init(device, w, h, hevc);
    filtered = av_frame_alloc();
    if (!filtered) throw std::bad_alloc();
    pool = av_hwframe_ctx_alloc(device);
    if (!pool) throw std::bad_alloc();
    auto* hw = reinterpret_cast<AVHWFramesContext*>(pool->data);
    hw->format = AV_PIX_FMT_VULKAN;
    hw->sw_format = AV_PIX_FMT_RGB0;
    hw->width = w;
    hw->height = h;
    auto* vk = static_cast<AVVulkanFramesContext*>(hw->hwctx);
    vk->usage = static_cast<VkImageUsageFlagBits>(
        VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
        VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT);
    require(av_hwframe_ctx_init(pool), "RGBA export pool");
    graph = avfilter_graph_alloc();
    if (!graph) throw std::bad_alloc();
    const auto* buffer = avfilter_get_by_name("buffer");
    const auto* scale = avfilter_get_by_name("libplacebo");
    const auto* output = avfilter_get_by_name("buffersink");
    if (!buffer || !scale || !output)
      throw std::runtime_error("Vulkan scaling filter unavailable");
    source = avfilter_graph_alloc_filter(graph, buffer, "composite");
    if (!source) throw std::bad_alloc();
    auto* args = av_buffersrc_parameters_alloc();
    if (!args) throw std::bad_alloc();
    args->format = AV_PIX_FMT_VULKAN;
    args->width = w;
    args->height = h;
    args->time_base = av_inv_q(fps);
    args->frame_rate = fps;
    args->sample_aspect_ratio = {1, 1};
    args->color_space = AVCOL_SPC_RGB;
    args->color_range = AVCOL_RANGE_JPEG;
    args->hw_frames_ctx = pool;
    int status = av_buffersrc_parameters_set(source, args);
    av_free(args);
    require(status, "configure export source");
    require(avfilter_init_str(source, nullptr), "open export source");
    AVFilterContext* convert =
        avfilter_graph_alloc_filter(graph, scale, "to_nv12");
    if (!convert) throw std::bad_alloc();
    convert->hw_device_ctx = av_buffer_ref(device);
    if (!convert->hw_device_ctx) throw std::bad_alloc();
    require(
        avfilter_init_str(convert,
                          "format=nv12:colorspace=bt709:range=tv:"
                          "color_primaries=bt709:color_trc=bt709:downscaler="
                          "bilinear:dithering=none:peak_detect=0"),
        "configure Vulkan RGB to NV12 conversion");
    require(avfilter_graph_create_filter(&sink, output, "video", nullptr,
                                         nullptr, graph),
            "open export output");
    require(avfilter_link(source, 0, convert, 0), "link export source");
    require(avfilter_link(convert, 0, sink, 0), "link export output");
    require(avfilter_graph_config(graph, nullptr), "configure Vulkan export");
  }
};
}  // namespace
extern "C" void* lumit_vk_export_open(AVBufferRef* device, int w, int h,
                                      int num, int den, bool hevc, char* error,
                                      size_t capacity) {
  try {
    auto frames = std::make_unique<ExportFrames>();
    frames->init(device, w, h, {num, den}, hevc);
    return frames.release();
  } catch (const std::exception& e) {
    std::snprintf(error, capacity, "%s", e.what());
    return nullptr;
  }
}
extern "C" void lumit_vk_export_free(void* opaque) {
  delete static_cast<ExportFrames*>(opaque);
}
extern "C" AVBufferRef* lumit_vk_export_rgba_pool(void* opaque) {
  return av_buffer_ref(static_cast<ExportFrames*>(opaque)->pool);
}
extern "C" AVBufferRef* lumit_vk_export_yuv_pool(void* opaque) {
  auto* pool = static_cast<ExportFrames*>(opaque)->delivery.pool;
  return pool ? av_buffer_ref(pool) : nullptr;
}
extern "C" int lumit_vk_export_send(void* opaque, AVFrame* rgb) {
  auto* frames = static_cast<ExportFrames*>(opaque);
  if (rgb) {
    rgb->colorspace = AVCOL_SPC_RGB;
    rgb->color_primaries = AVCOL_PRI_BT709;
    rgb->color_trc = AVCOL_TRC_BT709;
    rgb->color_range = AVCOL_RANGE_JPEG;
    rgb->sample_aspect_ratio = {1, 1};
    rgb->duration = 1;
  }
  return av_buffersrc_add_frame_flags(frames->source, rgb,
                                      AV_BUFFERSRC_FLAG_KEEP_REF);
}
extern "C" int lumit_vk_export_receive(void* opaque, AVFrame* yuv) {
  auto* frames = static_cast<ExportFrames*>(opaque);
  av_frame_unref(frames->filtered);
  int ret = av_buffersink_get_frame(frames->sink, frames->filtered);
  if (ret == AVERROR(EAGAIN) || ret == AVERROR_EOF) return 0;
  if (ret < 0) return ret;
  try {
    frames->delivery.copy(frames->filtered, yuv);
    return 1;
  } catch (const std::exception& e) {
    av_log(nullptr, AV_LOG_ERROR, "Vulkan encoder transfer: %s\n", e.what());
    return AVERROR_EXTERNAL;
  }
}
extern "C" int lumit_vk_export_image(AVFrame* frame, VkDevice device,
                                     uint32_t family, uint64_t* image,
                                     uint64_t* semaphore, uint64_t* value,
                                     int* layout) {
  auto* pool = reinterpret_cast<AVHWFramesContext*>(frame->hw_frames_ctx->data);
  auto* hw = static_cast<AVVulkanDeviceContext*>(pool->device_ctx->hwctx);
  if (hw->act_dev != device || pool->sw_format != AV_PIX_FMT_RGB0)
    return AVERROR(EINVAL);
  auto* vk = reinterpret_cast<AVVkFrame*>(frame->data[0]);
  auto* locks = static_cast<AVVulkanFramesContext*>(pool->hwctx);
  locks->lock_frame(pool, vk);
  bool ok = vk->queue_family[0] == VK_QUEUE_FAMILY_IGNORED ||
            vk->queue_family[0] == family;
  *image = reinterpret_cast<uint64_t>(vk->img[0]);
  *semaphore = reinterpret_cast<uint64_t>(vk->sem[0]);
  *value = vk->sem_value[0];
  *layout = vk->layout[0];
  locks->unlock_frame(pool, vk);
  return ok ? 0 : AVERROR(EINVAL);
}
extern "C" void lumit_vk_export_written(AVFrame* frame, uint64_t value) {
  auto* pool = reinterpret_cast<AVHWFramesContext*>(frame->hw_frames_ctx->data);
  auto* vk = reinterpret_cast<AVVkFrame*>(frame->data[0]);
  auto* locks = static_cast<AVVulkanFramesContext*>(pool->hwctx);
  locks->lock_frame(pool, vk);
  vk->layout[0] = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL;
  vk->access[0] = VK_ACCESS_TRANSFER_WRITE_BIT;
  vk->sem_value[0] = value;
  locks->unlock_frame(pool, vk);
}
