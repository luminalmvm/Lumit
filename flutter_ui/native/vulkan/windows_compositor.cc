#ifndef VK_USE_PLATFORM_WIN32_KHR
#define VK_USE_PLATFORM_WIN32_KHR
#endif
#include "windows_compositor.h"

#include <vector>

#include "flutter/fml/logging.h"
#include "flutter/shell/platform/windows/flutter_windows_engine.h"
#include "flutter/shell/platform/windows/flutter_windows_view.h"
#include "viewer_image.h"

namespace flutter {
namespace {
// An opt-in application launch test measures the first frame actually handed
// to the window system, including the first one that sampled a project image.
void TraceFirst(const char* event) {
  wchar_t file[32768];
  auto n = GetEnvironmentVariableW(L"LUMIT_VULKAN_TRACE", file, 32768);
  if (!n || n >= 32768) return;
  HANDLE trace =
      CreateFileW(file, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
                  nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (trace == INVALID_HANDLE_VALUE) return;
  FILETIME time;
  GetSystemTimePreciseAsFileTime(&time);
  ULARGE_INTEGER tick{};
  tick.LowPart = time.dwLowDateTime;
  tick.HighPart = time.dwHighDateTime;
  char line[128];
  auto bytes = snprintf(line, sizeof(line), "%llu %s\n",
                        (tick.QuadPart - 116444736000000000ULL) / 10, event);
  DWORD written{};
  if (bytes > 0) WriteFile(trace, line, bytes, &written, nullptr);
  CloseHandle(trace);
}
}  // namespace
struct CompositorVulkan::View {
  VkInstance instance{};
  VkSurfaceKHR surface{};
  PFN_vkDestroySurfaceKHR destroy{};
  HWND window{};
  std::unique_ptr<lumit::VulkanSwapchain> swap;
  int missed{};
  ~View() {
    swap.reset();
    if (surface) destroy(instance, surface, nullptr);
  }
};

struct CompositorVulkan::Store {
  std::shared_ptr<View> view;
  FlutterVulkanImage image{};
  bool presented = false;
  lumit::FrameBatch batch{};
};

std::unique_ptr<CompositorVulkan> CompositorVulkan::Create(
    FlutterWindowsEngine* engine) {
  auto host = std::unique_ptr<CompositorVulkan>(new CompositorVulkan(engine));
  // The runner loads its engine and bridge from the same package directory.
  HMODULE engine_module{};
  if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                              GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                          reinterpret_cast<LPCWSTR>(&CompositorVulkan::Create),
                          &engine_module))
    return nullptr;
  std::wstring file(32768, L'\0');
  auto length = GetModuleFileNameW(engine_module, file.data(),
                                   static_cast<DWORD>(file.size()));
  if (!length || length >= file.size()) return nullptr;
  file.resize(length);
  auto slash = file.find_last_of(L"/\\");
  if (slash == std::wstring::npos) return nullptr;
  file.replace(slash + 1, std::wstring::npos, L"lumit_bridge.dll");
  host->bridge_ =
      LoadLibraryExW(file.c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
  if (!host->bridge_) return nullptr;
  auto open = reinterpret_cast<LumitOpenDesktop>(
      GetProcAddress(host->bridge_, "lumit_vulkan_open_desktop"));
  host->close_ = reinterpret_cast<LumitCloseDesktop>(
      GetProcAddress(host->bridge_, "lumit_vulkan_close_desktop"));
  host->acquire_ = reinterpret_cast<LumitAcquireFrame>(
      GetProcAddress(host->bridge_, "lumit_vulkan_acquire_after_v1"));
  host->release_ = reinterpret_cast<LumitReleaseFrame>(
      GetProcAddress(host->bridge_, "lumit_vulkan_release_frame"));
  host->presentation_.report = reinterpret_cast<LumitReportFrame>(
      GetProcAddress(host->bridge_, "lumit_vulkan_frame_event_v1"));
  if (!open || !host->close_ || !host->acquire_ || !host->release_ ||
      !host->presentation_.report)
    return nullptr;
  host->lease_ = open(&host->info_);
  if (!host->lease_ || !host->info_) return nullptr;
  host->instance_ = static_cast<VkInstance>(host->info_->instance);
  host->physical_ = static_cast<VkPhysicalDevice>(host->info_->physical);
  host->device_ = static_cast<VkDevice>(host->info_->device);
  host->queue_ = static_cast<VkQueue>(host->info_->queue);
  host->family_ = host->info_->family;
  host->loader_ =
      LoadLibraryExW(L"vulkan-1.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!host->loader_) return nullptr;
  auto resolve = reinterpret_cast<PFN_vkGetInstanceProcAddr>(
      GetProcAddress(host->loader_, "vkGetInstanceProcAddr"));
  if (!host->vk_.Load(host->instance_, host->device_, resolve)) return nullptr;
  host->queue_access_ = lumit::UiQueue::Open(
      host->queue_, host->vk_.vkQueueSubmit, host->vk_.vkQueueWaitIdle,
      host->vk_.vkQueuePresentKHR, host->info_->queue_lock,
      host->info_->acquire_queue, host->info_->release_queue);
  host->vk_.vkQueueSubmit = &lumit::UiQueue::Submit;
  host->vk_.vkQueueWaitIdle = &lumit::UiQueue::Wait;
  host->vk_.vkQueuePresentKHR = &lumit::UiQueue::Present;
  auto support =
      reinterpret_cast<PFN_vkGetPhysicalDeviceWin32PresentationSupportKHR>(
          resolve(host->instance_,
                  "vkGetPhysicalDeviceWin32PresentationSupportKHR"));
  if (!support || !support(host->physical_, host->family_)) return nullptr;
  return host;
}

CompositorVulkan::~CompositorVulkan() {
  views_.clear();
  if (lease_) close_(lease_);
  if (bridge_) FreeLibrary(bridge_);
  if (loader_) FreeLibrary(loader_);
}

FlutterRendererConfig CompositorVulkan::Config() const {
  FlutterRendererConfig config{};
  config.type = kVulkan;
  auto& v = config.vulkan;
  v.struct_size = sizeof(v);
  v.version = VK_API_VERSION_1_3;
  v.instance = instance_;
  v.physical_device = physical_;
  v.device = device_;
  v.queue = queue_;
  v.queue_family_index = family_;
  v.enabled_instance_extensions =
      const_cast<const char**>(info_->instance_extensions);
  v.enabled_instance_extension_count = info_->instance_extension_count;
  v.enabled_device_extensions =
      const_cast<const char**>(info_->device_extensions);
  v.enabled_device_extension_count = info_->device_extension_count;
  v.get_instance_proc_address_callback = [](void* host, void* instance,
                                            const char* name) -> void* {
    return static_cast<FlutterWindowsEngine*>(host)->ResolveVulkanProc(instance,
                                                                       name);
  };
  // The embedder validates these entries even when it renders exclusively
  // through the multi-view FlutterCompositor supplied in FlutterProjectArgs.
  v.get_next_image_callback = [](void*, const FlutterFrameInfo*) {
    return FlutterVulkanImage{};
  };
  v.present_image_callback = [](void*, const FlutterVulkanImage*) {
    return false;
  };
  v.external_texture_frame_callback = [](void* host, int64_t token,
                                         FlutterVulkanExternalImage* out) {
    return static_cast<FlutterWindowsEngine*>(host)->PopulateVulkanTexture(
        token, out);
  };
  return config;
}

bool CompositorVulkan::AcquireTexture(int64_t token,
                                      FlutterVulkanExternalImage* out) {
  return lumit::AcquireViewerImage(vk_, device_, queue_, acquire_, release_,
                                    presentation_, token, out);
}

void CompositorVulkan::Detach(FlutterViewId id) {
  std::shared_ptr<View> gone;
  std::lock_guard<std::mutex> guard(views_lock_);
  auto found = views_.find(id);
  if (found == views_.end()) return;
  gone = std::move(found->second);
  views_.erase(found);
}

void CompositorVulkan::Tell(Notice notice) {
  static const UINT message = RegisterWindowMessageW(L"LumitGraphics");
  const HWND window = engine_->WindowForVulkanView(kImplicitViewId);
  if (window)
    PostMessageW(GetAncestor(window, GA_ROOT), message,
                 static_cast<WPARAM>(notice), 0);
}

void CompositorVulkan::Missed(FlutterViewId id, View& view, VkResult status) {
  if (first_window_ && status == VK_ERROR_FORMAT_NOT_SUPPORTED) {
    lost_ = true;
    Tell(Notice::kUnavailable);
    return;
  }
  if (status == VK_ERROR_DEVICE_LOST) {
    // Flutter's own images were on the device, so nothing can be drawn again
    // in this process. The runner reopens Lumit.
    if (!lost_) Tell(Notice::kLost);
    lost_ = true;
    return;
  }
  if (view.missed >= lumit::VulkanSwapchain::kRetries) return;
  ++view.missed;
  if (status == VK_ERROR_SURFACE_LOST_KHR) Detach(id);
  engine_->task_runner()->PostTask(
      [engine = engine_] { engine->ScheduleFrame(); });
}

std::shared_ptr<CompositorVulkan::View> CompositorVulkan::Attach(
    FlutterViewId id) {
  const HWND window = engine_->WindowForVulkanView(id);
  if (!window) return nullptr;
  std::lock_guard<std::mutex> guard(views_lock_);
  auto& entry = views_[id];
  if (entry && entry->window == window) return entry;
  auto view = std::make_shared<View>();
  view->instance = instance_;
  view->destroy = vk_.vkDestroySurfaceKHR;
  view->window = window;
  VkWin32SurfaceCreateInfoKHR ci{
      VK_STRUCTURE_TYPE_WIN32_SURFACE_CREATE_INFO_KHR};
  ci.hinstance = GetModuleHandleW(nullptr);
  ci.hwnd = window;
  auto create = reinterpret_cast<PFN_vkCreateWin32SurfaceKHR>(
      vk_.resolve(instance_, "vkCreateWin32SurfaceKHR"));
  if (!create || create(instance_, &ci, nullptr, &view->surface) != VK_SUCCESS)
    return nullptr;
  VkBool32 supported = VK_FALSE;
  if (vk_.vkGetPhysicalDeviceSurfaceSupportKHR(
          physical_, family_, view->surface, &supported) != VK_SUCCESS ||
      !supported)
    return nullptr;
  view->swap = std::make_unique<lumit::VulkanSwapchain>(
      vk_, physical_, device_, family_, queue_, view->surface);
  return entry = std::move(view);
}

bool CompositorVulkan::CreateBackingStore(
    const FlutterBackingStoreConfig& config, FlutterBackingStore* out) {
  if (lost_) return false;
  auto view = Attach(config.view_id);
  if (!view) {
    if (first_window_ && config.view_id == kImplicitViewId &&
        engine_->WindowForVulkanView(config.view_id)) {
      lost_ = true;
      Tell(Notice::kUnavailable);
    }
    return false;
  }
  // The runner marks a see-through window (windows/runner/backdrop.cpp).
  view->swap->SeeThrough(
      GetPropW(GetAncestor(view->window, GA_ROOT), L"LumitSeeThrough") !=
      nullptr);
  VkImage image{};
  VkFormat format{};
  VkExtent2D extent{static_cast<uint32_t>(config.size.width),
                    static_cast<uint32_t>(config.size.height)};
  const auto acquiring = lumit::FrameClock::now();
  const auto status = view->swap->Acquire(extent, &image, &format);
  if (status != VK_SUCCESS) {
    Missed(config.view_id, *view, status);
    return false;
  }
  if (view->swap->solid() && !solid_) {
    solid_ = true;
    Tell(Notice::kSolid);
  }
  auto* store = new Store{std::move(view)};
  store->image = {sizeof(FlutterVulkanImage), reinterpret_cast<uint64_t>(image),
                  static_cast<uint32_t>(format)};
  presentation_.Begin(store->batch, acquiring);
  out->type = kFlutterBackingStoreTypeVulkan;
  out->user_data = store;
  out->vulkan.struct_size = sizeof(FlutterVulkanBackingStore);
  out->vulkan.image = &store->image;
  out->vulkan.destruction_callback = [](void*) {};
  return true;
}

bool CompositorVulkan::CollectBackingStore(const FlutterBackingStore* out) {
  std::unique_ptr<Store> store(static_cast<Store*>(out->user_data));
  presentation_.End(store->batch);
  if (!store->presented) store->view->swap->Discard();
  return true;
}

bool CompositorVulkan::Present(FlutterWindowsView* view,
                               const FlutterLayer** layers, size_t count) {
  if (count == 0) {
    view->OnFramePresented();
    return true;
  }
  if (count != 1 || layers[0]->type != kFlutterLayerContentTypeBackingStore)
    return false;
  auto* store = static_cast<Store*>(layers[0]->backing_store->user_data);
  if (!store || !store->view || store->view->window != view->GetWindowHandle())
    return false;
  const auto presenting = lumit::FrameClock::now();
  const auto status =
      store->view->swap->Present(reinterpret_cast<VkImage>(store->image.image));
  store->presented = status == VK_SUCCESS || status == VK_SUBOPTIMAL_KHR;
  const bool showed_viewer = presentation_.End(
      store->batch, store->presented, lumit::ElapsedMicros(presenting));
  if (store->presented && first_window_) {
    TraceFirst("windowPresent");
    first_window_ = false;
  }
  if (showed_viewer && first_viewer_) {
    TraceFirst("viewerPresent");
    first_viewer_ = false;
  }
  if (!store->presented) {
    Missed(view->view_id(), *store->view, status);
    return false;
  }
  store->view->missed = 0;
  view->OnVulkanFramePresented(layers[0]->size.width, layers[0]->size.height);
  return true;
}
}  // namespace flutter
