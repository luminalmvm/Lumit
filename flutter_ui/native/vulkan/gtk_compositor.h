#pragma once
#include <gtk/gtk.h>

#include <atomic>
#include <map>
#include <memory>
#include <mutex>

#include "desktop_device.h"
#include "flutter/shell/platform/embedder/embedder.h"
#include "flutter/shell/platform/embedder/ui_queue.h"
#include "gtk_surface.h"
#include "swapchain.h"

namespace lumit {
class GtkCompositor {
 public:
  static std::unique_ptr<GtkCompositor> Open();
  ~GtkCompositor();
  FlutterRendererConfig Config() const;
  bool Attach(FlutterViewId, GtkWidget*);
  void Position(FlutterViewId, GtkWidget*);
  void Detach(FlutterViewId);
  bool Create(const FlutterBackingStoreConfig&, FlutterBackingStore*);
  bool Collect(const FlutterBackingStore*);
  bool Present(const FlutterPresentViewInfo&);
  bool Sample(int64_t, FlutterVulkanExternalImage*);
  void* Resolve(void* instance, const char* name) const {
    return reinterpret_cast<void*>(
        vk_.resolve(static_cast<VkInstance>(instance), name));
  }
  uint64_t Reads(uint64_t token) const { return reads_(token); }

 private:
  GtkCompositor() = default;
  struct View {
    std::shared_ptr<GtkSurface> native;
    std::unique_ptr<VulkanSwapchain> swap;
  };
  struct Store {
    std::shared_ptr<View> view;
    FlutterVulkanImage image;
    bool presented{};
    FrameBatch batch{};
  };
  std::shared_ptr<View> Find(FlutterViewId);
  void* bridge_{};
  void* loader_{};
  LumitCloseDesktop close_{};
  LumitAcquireFrame acquire_{};
  LumitReleaseFrame release_{};
  uint64_t (*reads_)(uint64_t){};
  void* lease_{};
  const LumitVulkanDevice* info_{};
  VkInstance instance_{};
  VkPhysicalDevice physical_{};
  VkDevice device_{};
  VkQueue queue_{};
  uint32_t family_{};
  VulkanDispatch vk_;
  UiQueue::Lease queue_access_;
  Presentation presentation_;
  bool first_window_{true};
  bool first_viewer_{true};
  std::mutex lock_;
  std::map<FlutterViewId, std::shared_ptr<View>> views_;
};
}  // namespace lumit
