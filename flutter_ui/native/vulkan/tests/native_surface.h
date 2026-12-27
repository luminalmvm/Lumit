#ifdef _WIN32
#define VK_USE_PLATFORM_WIN32_KHR
#include <windows.h>
#else
#include <gdk/gdkwayland.h>

#include "../gtk_surface.h"
#endif
#include <vulkan/vulkan.h>
#ifdef _WIN32
#include <vulkan/vulkan_win32.h>
#endif

struct NativeSurface {
#ifdef _WIN32
  HWND window = CreateWindowExW(
      WS_EX_TOOLWINDOW, L"STATIC", L"Lumit Vulkan test", WS_POPUP, 0, 0, 64, 64,
      nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
  const char* ext = VK_KHR_WIN32_SURFACE_EXTENSION_NAME;
  VkResult create(VkInstance i, VkSurfaceKHR* s) {
    VkWin32SurfaceCreateInfoKHR ci{
        VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR};
    ci.hinstance = GetModuleHandleW(nullptr);
    ci.hwnd = window;
    return vkCreateWin32SurfaceKHR(i, &ci, nullptr, s);
  }
  void resize() {
    SetWindowPos(window, nullptr, 0, 0, 128, 64,
                 SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER);
  }
  void events() {}
  void release(VkInstance instance, VkSurfaceKHR surface) {
    vkDestroySurfaceKHR(instance, surface, nullptr);
  }
  ~NativeSurface() { DestroyWindow(window); }
#else
  GtkWidget* window{};
  GtkWidget* area{};
  const char* ext{};
  std::shared_ptr<lumit::GtkSurface> surface;
  NativeSurface() {
    gtk_init(nullptr, nullptr);
    window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    area = gtk_drawing_area_new();
    gtk_widget_set_size_request(area, 64, 64);
    gtk_container_add(GTK_CONTAINER(window), area);
    gtk_widget_show_all(window);
    events();
    ext = GDK_IS_WAYLAND_DISPLAY(gtk_widget_get_display(window))
              ? "VK_KHR_wayland_surface"
              : "VK_KHR_xlib_surface";
  }
  void events() {
    while (gtk_events_pending()) gtk_main_iteration();
  }
  VkResult create(VkInstance instance, VkSurfaceKHR* out) {
    lumit::VulkanDispatch vk{};
    vk.resolve = vkGetInstanceProcAddr;
    vk.vkDestroySurfaceKHR = vkDestroySurfaceKHR;
    surface = lumit::GtkSurface::Create(area, instance, vk);
    if (!surface) return VK_ERROR_INITIALIZATION_FAILED;
    *out = surface->surface();
    return VK_SUCCESS;
  }
  void resize() {
    gtk_widget_set_size_request(area, 128, 64);
    gtk_window_resize(GTK_WINDOW(window), 128, 64);
    for (int i = 0; i < 100 && gtk_widget_get_allocated_width(area) != 128;
         ++i) {
      events();
      g_usleep(1000);
    }
    surface->Position(area);
  }
  void release(VkInstance, VkSurfaceKHR) { surface.reset(); }
  ~NativeSurface() { gtk_widget_destroy(window); }
#endif
};
