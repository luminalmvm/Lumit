#pragma once

#include <vulkan/vulkan.h>
#include <windows.h>

#include <map>
#include <memory>

#include "desktop_device.h"
#include "flutter/shell/platform/embedder/ui_queue.h"
#include "flutter/shell/platform/windows/compositor.h"
#include "swapchain.h"

namespace flutter {
class FlutterWindowsEngine;

// The Windows shell still owns the Flutter engine, input, window lifecycle and
// plugins. Each Flutter view acquires and renders directly into its own WSI
// image.
class CompositorVulkan final : public Compositor {
 public:
  static std::unique_ptr<CompositorVulkan> Create(FlutterWindowsEngine* engine);
  ~CompositorVulkan() override;
  FlutterRendererConfig Config() const;
  void* Resolve(void* instance, const char* name) const {
    return reinterpret_cast<void*>(
        vk_.resolve(static_cast<VkInstance>(instance), name));
  }
  bool AcquireTexture(int64_t token, FlutterVulkanExternalImage* out);

  bool CreateBackingStore(const FlutterBackingStoreConfig&,
                          FlutterBackingStore*) override;
  bool CollectBackingStore(const FlutterBackingStore*) override;
  bool Present(FlutterWindowsView*, const FlutterLayer**, size_t) override;

 private:
  explicit CompositorVulkan(FlutterWindowsEngine* engine) : engine_(engine) {}
  struct View;
  struct Store;
  FlutterWindowsEngine* engine_;
  HMODULE bridge_{};
  LumitCloseDesktop close_{};
  LumitAcquireFrame acquire_{};
  LumitReleaseFrame release_{};
  void* lease_{};
  const LumitVulkanDevice* info_{};
  HMODULE loader_{};
  lumit::VulkanDispatch vk_;
  lumit::UiQueue::Lease queue_access_;
  bool first_window_{true};
  bool first_viewer_{true};
  lumit::Presentation presentation_;
  VkInstance instance_{};
  VkPhysicalDevice physical_{};
  VkDevice device_{};
  VkQueue queue_{};
  uint32_t family_{};
  std::map<FlutterViewId, std::shared_ptr<View>> views_;
};
}  // namespace flutter
