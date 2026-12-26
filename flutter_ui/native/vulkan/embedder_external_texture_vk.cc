#include "flutter/shell/platform/embedder/embedder_external_texture_vk.h"

#include "flutter/display_list/image/dl_image_skia.h"
#include "third_party/skia/include/core/SkColorSpace.h"
#include "third_party/skia/include/gpu/ganesh/GrBackendSurface.h"
#include "third_party/skia/include/gpu/ganesh/GrDirectContext.h"
#include "third_party/skia/include/gpu/ganesh/SkImageGanesh.h"
#include "third_party/skia/include/gpu/ganesh/vk/GrVkBackendSurface.h"
#include "third_party/skia/include/gpu/ganesh/vk/GrVkTypes.h"

namespace flutter {
void EmbedderExternalTextureVK::Paint(PaintContext& context,
                                      const DlRect& bounds, bool freeze,
                                      DlImageSampling sampling) {
  FlutterVulkanExternalImage acquired{};
  if (last_) acquired.draw_context = draw_context_;
  if ((!freeze || !last_) && context.gr_context && callback_(Id(), &acquired)) {
    GrVkImageInfo info{};
    info.fImage = reinterpret_cast<VkImage>(acquired.image);
    info.fImageLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
    info.fImageTiling = VK_IMAGE_TILING_OPTIMAL;
    info.fFormat = static_cast<VkFormat>(acquired.format);
    info.fImageUsageFlags = VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
                            VK_IMAGE_USAGE_TRANSFER_DST_BIT |
                            VK_IMAGE_USAGE_SAMPLED_BIT;
    info.fSampleCount = 1;
    info.fLevelCount = 1;
    auto backend =
        GrBackendTextures::MakeVk(acquired.width, acquired.height, info);
    const auto colour = info.fFormat == VK_FORMAT_B8G8R8A8_UNORM
                            ? kBGRA_8888_SkColorType
                            : kRGBA_8888_SkColorType;
    auto image = SkImages::BorrowTextureFrom(
        context.gr_context, backend, kTopLeft_GrSurfaceOrigin, colour,
        kPremul_SkAlphaType, nullptr, acquired.release, acquired.user_data);
    if (image) {
      last_ = DlImageSkia::Make(std::move(image));
      draw_context_ = acquired.draw_context;
      did_draw_ = acquired.did_draw;
    }
  }
  if (last_) {
    context.canvas->DrawImageRect(last_, DlRect::Make(last_->GetBounds()),
                                  bounds, sampling, context.paint);
    if (did_draw_) did_draw_(draw_context_);
  }
}
}  // namespace flutter
