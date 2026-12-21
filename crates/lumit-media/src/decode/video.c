#define VK_NO_PROTOTYPES
#include <libavutil/hwcontext_vulkan.h>
#include <libavutil/version.h>

#if LIBAVUTIL_VERSION_MAJOR != 60 || LIBAVUTIL_VERSION_MINOR < 26
#error FFmpeg 8.1 Vulkan headers required
#endif

typedef struct {
    PFN_vkGetInstanceProcAddr get_proc_addr;
    uint64_t instance, physical, device;
    const VkPhysicalDeviceFeatures2 *features;
    const char *const *instance_extensions;
    int32_t instance_count;
    const char *const *device_extensions;
    int32_t device_count;
    uint32_t graphics_family, video_family, video_caps;
} DeviceDesc;

typedef struct {
    uint64_t device, physical, image, semaphore, value;
    int32_t layout;
    uint32_t width, height, bytes_per_sample;
} PlaneSource;

int lumit_video_setup(AVHWDeviceContext *ctx, const DeviceDesc *in) {
    if (!ctx || !ctx->hwctx || ctx->type != AV_HWDEVICE_TYPE_VULKAN ||
        !in->get_proc_addr || !in->instance || !in->physical || !in->device ||
        !in->features || in->features->sType != VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2 ||
        !in->video_caps || in->graphics_family == in->video_family || in->graphics_family > INT32_MAX ||
        in->video_family > INT32_MAX || in->instance_count < 0 || in->device_count < 1 ||
        (in->instance_count && !in->instance_extensions) || !in->device_extensions)
        return 0;
    AVVulkanDeviceContext *d = ctx->hwctx;
    d->get_proc_addr = in->get_proc_addr;
    d->inst = (VkInstance)in->instance;
    d->phys_dev = (VkPhysicalDevice)in->physical;
    d->act_dev = (VkDevice)in->device;
    d->device_features = *in->features;
    d->enabled_inst_extensions = in->instance_extensions;
    d->nb_enabled_inst_extensions = in->instance_count;
    d->enabled_dev_extensions = in->device_extensions;
    d->nb_enabled_dev_extensions = in->device_count;
#if FF_API_VULKAN_FIXED_QUEUES
    d->queue_family_index = d->queue_family_tx_index = d->queue_family_comp_index = (int)in->graphics_family;
    d->nb_graphics_queues = d->nb_tx_queues = d->nb_comp_queues = 1;
    d->queue_family_encode_index = -1;
    d->queue_family_decode_index = (int)in->video_family;
    d->nb_decode_queues = 1;
#endif
    d->nb_qf = 2;
    d->qf[0].idx = (int)in->graphics_family;
    d->qf[0].num = 1;
    d->qf[0].flags = VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT | VK_QUEUE_TRANSFER_BIT;
    d->qf[1].idx = (int)in->video_family;
    d->qf[1].num = 1;
    d->qf[1].flags = VK_QUEUE_VIDEO_DECODE_BIT_KHR;
    d->qf[1].video_caps = (VkVideoCodecOperationFlagBitsKHR)in->video_caps;
    return 1;
}

int lumit_video_snapshot(const AVFrame *frame, PlaneSource *out) {
    if (!frame || frame->format != AV_PIX_FMT_VULKAN || !frame->data[0] || !frame->hw_frames_ctx ||
        frame->width < 2 || frame->height < 2 || (frame->width | frame->height) & 1 ||
        frame->crop_left || frame->crop_top || frame->crop_right || frame->crop_bottom ||
        frame->decode_error_flags || (frame->flags & (AV_FRAME_FLAG_CORRUPT | AV_FRAME_FLAG_INTERLACED)))
        return 0;
    AVHWFramesContext *fc = (void *)frame->hw_frames_ctx->data;
    if (!fc || !fc->device_ctx || fc->device_ctx->type != AV_HWDEVICE_TYPE_VULKAN ||
        frame->width > fc->width || frame->height > fc->height)
        return 0;
    AVVulkanFramesContext *v = fc->hwctx;
    AVVulkanDeviceContext *dev = fc->device_ctx->hwctx;
    AVVkFrame *im = (AVVkFrame *)frame->data[0];
    if (!v || !dev || !v->lock_frame || !v->unlock_frame || v->nb_layers != 1 ||
        !(v->usage & VK_IMAGE_USAGE_TRANSFER_SRC_BIT) || !im->img[0] || im->img[1])
        return 0;
    if (fc->sw_format == AV_PIX_FMT_NV12 && v->format[0] == VK_FORMAT_G8_B8R8_2PLANE_420_UNORM)
        out->bytes_per_sample = 1;
    else if (fc->sw_format == AV_PIX_FMT_P010LE &&
             v->format[0] == VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16)
        out->bytes_per_sample = 2;
    else
        return 0;
    out->device = (uint64_t)dev->act_dev;
    out->physical = (uint64_t)dev->phys_dev;
    out->width = (uint32_t)frame->width;
    out->height = (uint32_t)frame->height;
    v->lock_frame(fc, im);
    out->image = (uint64_t)im->img[0];
    out->semaphore = (uint64_t)im->sem[0];
    out->value = im->sem_value[0];
    out->layout = im->layout[0];
    uint32_t family = im->queue_family[0];
    v->unlock_frame(fc, im);
    return family == VK_QUEUE_FAMILY_IGNORED && out->semaphore && out->value != UINT64_MAX &&
           (out->layout == VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL ||
            (out->layout == VK_IMAGE_LAYOUT_VIDEO_DECODE_DPB_KHR && (v->usage & VK_IMAGE_USAGE_VIDEO_DECODE_DPB_BIT_KHR)) ||
            (out->layout == VK_IMAGE_LAYOUT_VIDEO_DECODE_DST_KHR && (v->usage & VK_IMAGE_USAGE_VIDEO_DECODE_DST_BIT_KHR)));
}

int lumit_video_publish(const AVFrame *frame, const PlaneSource *before) {
    AVHWFramesContext *fc = (void *)frame->hw_frames_ctx->data;
    AVVulkanFramesContext *v = fc->hwctx;
    AVVkFrame *im = (AVVkFrame *)frame->data[0];
    v->lock_frame(fc, im);
    int same = im->sem_value[0] == before->value && (uint64_t)im->sem[0] == before->semaphore &&
               (uint64_t)im->img[0] == before->image && (int32_t)im->layout[0] == before->layout &&
               im->queue_family[0] == VK_QUEUE_FAMILY_IGNORED;
    if (same)
        im->sem_value[0]++;
    v->unlock_frame(fc, im);
    return same;
}
