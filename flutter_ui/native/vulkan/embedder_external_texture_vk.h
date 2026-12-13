#pragma once
#include <functional>

#include "flutter/common/graphics/texture.h"
#include "flutter/shell/platform/embedder/embedder.h"

namespace flutter {
class EmbedderExternalTextureVK final : public Texture {
 public:
  using Callback = std::function<bool(int64_t, FlutterVulkanExternalImage*)>;
  EmbedderExternalTextureVK(int64_t id, Callback callback)
      : Texture(id), callback_(std::move(callback)) {}
  void Paint(PaintContext&, const DlRect&, bool freeze,
             DlImageSampling) override;
  void OnGrContextCreated() override {}
  void OnGrContextDestroyed() override { last_.reset(); }
  void MarkNewFrameAvailable() override { last_.reset(); }
  void OnTextureUnregistered() override { last_.reset(); }

 private:
  Callback callback_;
  sk_sp<DlImage> last_;
  void* draw_context_{};
  void (*did_draw_)(void*){};
};
}  // namespace flutter
