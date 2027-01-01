#pragma once
#include <gtk/gtk.h>

#include <atomic>
#include <map>
#include <memory>
#include <mutex>
#include <utility>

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
  bool Attached(FlutterViewId id) { return Find(id) != nullptr; }
  void SeeThrough(bool on) { see_through_ = on; }
  std::pair<uint64_t, uint64_t> NextFrame(uint64_t now);
  // Whether the frame just refused is worth asking for again.
  bool Retry() { return std::exchange(retry_, false); }

 private:
  GtkCompositor() = default;
  struct View {
    std::shared_ptr<GtkSurface> native;
    std::unique_ptr<VulkanSwapchain> swap;
    int missed{};
  };
  struct Store {
    std::shared_ptr<View> view;
    FlutterVulkanImage image;
    bool presented{};
    FrameBatch batch{};
  };
  std::shared_ptr<View> Find(FlutterViewId);
  // What the application's "graphics" action is told
  // (flutter_ui/linux/runner/my_application.cc).
  enum class Notice : gint32 { kLost = 1, kSolid = 2, kUnavailable = 3 };
  void Missed(View& view, VkResult status);
  void Tell(Notice notice);
  uint64_t SlowestInterval();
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
  std::atomic_bool see_through_{};
  bool retry_{};
  bool lost_{};
  bool solid_{};
  uint64_t start_{};
  uint64_t interval_{};
  uint64_t measured_{};
  std::mutex lock_;
  std::map<FlutterViewId, std::shared_ptr<View>> views_;
};
}  // namespace lumit
