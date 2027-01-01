#pragma once
#include <gtk/gtk.h>

#include <memory>

#include "dispatch.h"

namespace lumit {
// Create and position native surfaces on GTK's platform thread. The raster
// thread only needs the resulting Vulkan handle.
class GtkSurface {
 public:
  static std::shared_ptr<GtkSurface> Create(GtkWidget*, VkInstance,
                                            const VulkanDispatch&);
  ~GtkSurface();
  void Position(GtkWidget*);
  void Leave();
  int VisibleMillihertz() const;
  VkSurfaceKHR surface() const { return surface_; }

 private:
  GtkSurface() = default;
  struct Native;
  std::unique_ptr<Native> native_;
  GdkWindow* window_{};
  VkInstance instance_{};
  PFN_vkDestroySurfaceKHR destroy_{};
  VkSurfaceKHR surface_{};
};
}  // namespace lumit
