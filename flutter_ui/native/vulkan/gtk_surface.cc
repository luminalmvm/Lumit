#define VK_USE_PLATFORM_WAYLAND_KHR
#define VK_USE_PLATFORM_XLIB_KHR
#include "gtk_surface.h"

#include <X11/Xlib.h>
#include <X11/extensions/shape.h>
#include <gdk/gdkwayland.h>
#include <gdk/gdkx.h>
#include <wayland-client.h>

#include <algorithm>
#include <cstring>
#include <vector>

namespace lumit {
struct GtkSurface::Native {
  Display* xdisplay{};
  Window xwindow{};
  wl_compositor* compositor{};
  wl_subcompositor* subcompositor{};
  wl_subsurface* subsurface{};
  wl_surface* child{};
  std::vector<wl_output*> outputs;
  ~Native() {
    if (subsurface) wl_subsurface_destroy(subsurface);
    if (child) wl_surface_destroy(child);
    if (subcompositor) wl_subcompositor_destroy(subcompositor);
    if (xwindow) XDestroyWindow(xdisplay, xwindow);
  }
};

std::shared_ptr<GtkSurface> GtkSurface::Create(GtkWidget* widget,
                                               VkInstance instance,
                                               const VulkanDispatch& vk) {
  auto window = gtk_widget_get_window(gtk_widget_get_toplevel(widget));
  if (!window) return nullptr;
  auto display = gdk_window_get_display(window);
  auto host = std::shared_ptr<GtkSurface>(new GtkSurface);
  host->window_ = window;
  host->instance_ = instance;
  host->destroy_ = vk.vkDestroySurfaceKHR;
  host->native_ = std::make_unique<Native>();
  auto& n = *host->native_;
  if (GDK_IS_X11_DISPLAY(display)) {
    n.xdisplay = gdk_x11_display_get_xdisplay(display);
    n.xwindow = XCreateSimpleWindow(n.xdisplay, gdk_x11_window_get_xid(window),
                                    0, 0, 1, 1, 0, 0, 0);
    // Keep pointer and keyboard events on GTK's own input widgets.
    XShapeCombineRectangles(n.xdisplay, n.xwindow, ShapeInput, 0, 0, nullptr, 0,
                            ShapeSet, Unsorted);
    XMapWindow(n.xdisplay, n.xwindow);
    auto create = reinterpret_cast<PFN_vkCreateXlibSurfaceKHR>(
        vk.resolve(instance, "vkCreateXlibSurfaceKHR"));
    VkXlibSurfaceCreateInfoKHR ci{
        VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR};
    ci.dpy = n.xdisplay;
    ci.window = n.xwindow;
    if (!create ||
        create(instance, &ci, nullptr, &host->surface_) != VK_SUCCESS)
      return nullptr;
  } else if (GDK_IS_WAYLAND_DISPLAY(display)) {
    auto parent = gdk_wayland_window_get_wl_surface(window);
    auto wl = gdk_wayland_display_get_wl_display(display);
    n.compositor = gdk_wayland_display_get_wl_compositor(display);
    if (!parent || !wl || !n.compositor) return nullptr;
    auto registry = wl_display_get_registry(wl);
    // Limit this synchronous round trip to our private registry. Dispatching
    // GTK's default event queue here can re-enter widget realization.
    auto events = wl_display_create_queue(wl);
    wl_proxy_set_queue(reinterpret_cast<wl_proxy*>(registry), events);
    static const wl_registry_listener listener{
        [](void* data, wl_registry* reg, uint32_t name, const char* iface,
           uint32_t) {
          if (std::strcmp(iface, wl_subcompositor_interface.name) == 0) {
            static_cast<Native*>(data)->subcompositor =
                static_cast<wl_subcompositor*>(wl_registry_bind(
                    reg, name, &wl_subcompositor_interface, 1));
          }
        },
        [](void*, wl_registry*, uint32_t) {}};
    wl_registry_add_listener(registry, &listener, &n);
    const int roundtrip = wl_display_roundtrip_queue(wl, events);
    if (n.subcompositor)
      wl_proxy_set_queue(reinterpret_cast<wl_proxy*>(n.subcompositor), nullptr);
    wl_registry_destroy(registry);
    wl_event_queue_destroy(events);
    if (roundtrip < 0 || !n.subcompositor) return nullptr;
    n.child = wl_compositor_create_surface(n.compositor);
    if (wl_surface_get_version(n.child) < 6) {
      static const wl_surface_listener crossings = [] {
        wl_surface_listener on{};
        on.enter = [](void* data, wl_surface*, wl_output* output) {
          static_cast<Native*>(data)->outputs.push_back(output);
        };
        on.leave = [](void* data, wl_surface*, wl_output* output) {
          auto& outputs = static_cast<Native*>(data)->outputs;
          outputs.erase(std::remove(outputs.begin(), outputs.end(), output),
                        outputs.end());
        };
        return on;
      }();
      wl_surface_add_listener(n.child, &crossings, &n);
    }
    n.subsurface =
        wl_subcompositor_get_subsurface(n.subcompositor, n.child, parent);
    wl_subsurface_set_desync(n.subsurface);
    gtk_widget_queue_draw(gtk_widget_get_toplevel(widget));
    auto empty = wl_compositor_create_region(n.compositor);
    wl_surface_set_input_region(n.child, empty);
    wl_region_destroy(empty);
    auto create = reinterpret_cast<PFN_vkCreateWaylandSurfaceKHR>(
        vk.resolve(instance, "vkCreateWaylandSurfaceKHR"));
    VkWaylandSurfaceCreateInfoKHR ci{
        VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR};
    ci.display = wl;
    ci.surface = n.child;
    if (!create ||
        create(instance, &ci, nullptr, &host->surface_) != VK_SUCCESS)
      return nullptr;
  } else {
    return nullptr;
  }
  host->Position(widget);
  return host;
}

void GtkSurface::Position(GtkWidget* widget) {
  gint x = 0, y = 0;
  gtk_widget_translate_coordinates(widget, gtk_widget_get_toplevel(widget), 0,
                                   0, &x, &y);
  const int scale = gtk_widget_get_scale_factor(widget);
  if (native_->xwindow) {
    auto width = std::max(1, gtk_widget_get_allocated_width(widget) * scale);
    auto height = std::max(1, gtk_widget_get_allocated_height(widget) * scale);
    XMoveResizeWindow(native_->xdisplay, native_->xwindow, x * scale, y * scale,
                      width, height);
    XFlush(native_->xdisplay);
  } else if (native_->subsurface) {
    wl_subsurface_set_position(native_->subsurface, x, y);
    gtk_widget_queue_draw(gtk_widget_get_toplevel(widget));
    if (wl_surface_get_version(native_->child) >=
        WL_SURFACE_SET_BUFFER_SCALE_SINCE_VERSION)
      wl_surface_set_buffer_scale(native_->child, scale);
  }
}

int GtkSurface::VisibleMillihertz() const {
  if (!gdk_window_is_visible(window_)) return 0;
  auto* display = gdk_window_get_display(window_);
  const auto rate = [](GdkMonitor* monitor) {
    const int found = monitor ? gdk_monitor_get_refresh_rate(monitor) : 0;
    return found >= 20'000 && found <= 1'000'000 ? found : 60'000;
  };
  const auto& on = native_->outputs;
  int slowest = 0;
  for (int i = 0; !on.empty() && i < gdk_display_get_n_monitors(display); i++) {
    auto* monitor = gdk_display_get_monitor(display, i);
    if (std::find(on.begin(), on.end(),
                  gdk_wayland_monitor_get_wl_output(monitor)) != on.end())
      slowest = slowest ? std::min(slowest, rate(monitor)) : rate(monitor);
  }
  return slowest ? slowest
                 : rate(gdk_display_get_monitor_at_window(display, window_));
}

// X destroys what a window holds along with it, and a frame still being drawn
// can keep this one longer than that.
void GtkSurface::Leave() {
  if (!native_->xwindow) return;
  XUnmapWindow(native_->xdisplay, native_->xwindow);
  XReparentWindow(native_->xdisplay, native_->xwindow,
                  DefaultRootWindow(native_->xdisplay), 0, 0);
}

GtkSurface::~GtkSurface() {
  if (surface_) destroy_(instance_, surface_, nullptr);
  // The raster thread can be the last to let go, and Xlib is GTK's.
  g_main_context_invoke(
      nullptr,
      [](gpointer native) -> gboolean {
        delete static_cast<Native*>(native);
        return G_SOURCE_REMOVE;
      },
      native_.release());
}
}  // namespace lumit
