#include "gtk_compositor.h"

#include <dlfcn.h>

#include <algorithm>
#include <cstdio>

#include "viewer_image.h"

namespace lumit {
namespace {
void TraceFirst(const char* event) {
  const char* path = g_getenv("LUMIT_VULKAN_TRACE");
  if (!path || !*path) return;
  if (FILE* f = std::fopen(path, "a")) {
    std::fprintf(f, "%" G_GINT64_FORMAT " %s\n", g_get_real_time(), event);
    std::fclose(f);
  }
}
}  // namespace

std::unique_ptr<GtkCompositor> GtkCompositor::Open() {
  auto h = std::unique_ptr<GtkCompositor>(new GtkCompositor);
  // Load the Rust bridge beside the GTK engine; use its owning package
  // directory rather than the process environment or current directory.
  Dl_info origin{};
  if (!dladdr(reinterpret_cast<const void*>(&GtkCompositor::Open), &origin) ||
      !origin.dli_fname)
    return nullptr;
  g_autofree char* directory = g_path_get_dirname(origin.dli_fname);
  g_autofree char* path =
      g_build_filename(directory, "liblumit_bridge.so", nullptr);
  h->bridge_ = dlopen(path, RTLD_NOW | RTLD_LOCAL);
  h->loader_ = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
  if (!h->bridge_ || !h->loader_) return nullptr;
  auto open = reinterpret_cast<LumitOpenDesktop>(
      dlsym(h->bridge_, "lumit_vulkan_open_desktop"));
  h->close_ = reinterpret_cast<LumitCloseDesktop>(
      dlsym(h->bridge_, "lumit_vulkan_close_desktop"));
  h->acquire_ = reinterpret_cast<LumitAcquireFrame>(
      dlsym(h->bridge_, "lumit_vulkan_acquire_after_v1"));
  h->release_ = reinterpret_cast<LumitReleaseFrame>(
      dlsym(h->bridge_, "lumit_vulkan_release_frame"));
  h->reads_ = reinterpret_cast<decltype(h->reads_)>(
      dlsym(h->bridge_, "lumit_vulkan_frame_reads"));
  h->presentation_.report = reinterpret_cast<LumitReportFrame>(
      dlsym(h->bridge_, "lumit_vulkan_frame_event_v1"));
  if (!open || !h->close_ || !h->acquire_ || !h->release_ || !h->reads_ ||
      !h->presentation_.report)
    return nullptr;
  h->lease_ = open(&h->info_);
  if (!h->lease_ || !h->info_) return nullptr;
  auto i = h->info_;
  h->instance_ = static_cast<VkInstance>(i->instance);
  h->device_ = static_cast<VkDevice>(i->device);
  h->physical_ = static_cast<VkPhysicalDevice>(i->physical);
  h->queue_ = static_cast<VkQueue>(i->queue);
  h->family_ = i->family;
  auto resolve = reinterpret_cast<PFN_vkGetInstanceProcAddr>(
      dlsym(h->loader_, "vkGetInstanceProcAddr"));
  if (!h->vk_.Load(h->instance_, h->device_, resolve)) return nullptr;
  h->queue_access_ =
      UiQueue::Open(h->queue_, h->vk_.vkQueueSubmit, h->vk_.vkQueueWaitIdle,
                    h->vk_.vkQueuePresentKHR, h->info_->queue_lock,
                    h->info_->acquire_queue, h->info_->release_queue);
  h->vk_.vkQueueSubmit = &UiQueue::Submit;
  h->vk_.vkQueueWaitIdle = &UiQueue::Wait;
  h->vk_.vkQueuePresentKHR = &UiQueue::Present;
  return h;
}

GtkCompositor::~GtkCompositor() {
  views_.clear();
  if (lease_) close_(lease_);
  if (bridge_) dlclose(bridge_);
  if (loader_) dlclose(loader_);
}

FlutterRendererConfig GtkCompositor::Config() const {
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
  v.get_next_image_callback = [](void*, const FlutterFrameInfo*) {
    return FlutterVulkanImage{};
  };
  v.present_image_callback = [](void*, const FlutterVulkanImage*) {
    return false;
  };
  return config;
}

bool GtkCompositor::Sample(int64_t token, FlutterVulkanExternalImage* out) {
  return lumit::AcquireViewerImage(vk_, device_, queue_, acquire_, release_,
                                    presentation_, token, out);
}
std::shared_ptr<GtkCompositor::View> GtkCompositor::Find(FlutterViewId id) {
  std::lock_guard<std::mutex> guard(lock_);
  auto it = views_.find(id);
  return it == views_.end() ? nullptr : it->second;
}
bool GtkCompositor::Attach(FlutterViewId id, GtkWidget* area) {
  auto view = std::make_shared<View>();
  view->native = GtkSurface::Create(area, instance_, vk_);
  if (!view->native) return false;
  VkBool32 supported = VK_FALSE;
  if (vk_.vkGetPhysicalDeviceSurfaceSupportKHR(physical_, family_,
                                               view->native->surface(),
                                               &supported) != VK_SUCCESS ||
      !supported)
    return false;
  view->swap = std::make_unique<VulkanSwapchain>(
      vk_, physical_, device_, family_, queue_, view->native->surface());
  std::lock_guard<std::mutex> guard(lock_);
  views_[id] = std::move(view);
  return true;
}
void GtkCompositor::Position(FlutterViewId id, GtkWidget* area) {
  if (auto view = Find(id)) view->native->Position(area);
}
void GtkCompositor::Detach(FlutterViewId id) {
  std::lock_guard<std::mutex> guard(lock_);
  if (auto gone = views_.extract(id)) gone.mapped()->native->Leave();
}
std::pair<uint64_t, uint64_t> GtkCompositor::NextFrame(uint64_t now) {
  if (now - measured_ >= 250'000'000) {
    interval_ = SlowestInterval();
    measured_ = now;
  }
  start_ = std::max(now, start_ + interval_);
  return {start_, start_ + interval_};
}
uint64_t GtkCompositor::SlowestInterval() {
  int slowest = 0;
  std::lock_guard<std::mutex> guard(lock_);
  for (const auto& [id, view] : views_) {
    const int rate = view->native->VisibleMillihertz();
    if (rate && (!slowest || rate < slowest)) slowest = rate;
  }
  return 1'000'000'000'000 / (slowest ? slowest : 60'000);
}
void GtkCompositor::Tell(Notice notice) {
  g_idle_add(
      [](gpointer data) -> gboolean {
        if (auto* app = g_application_get_default())
          g_action_group_activate_action(
              G_ACTION_GROUP(app), "graphics",
              g_variant_new_int32(GPOINTER_TO_INT(data)));
        return G_SOURCE_REMOVE;
      },
      GINT_TO_POINTER(static_cast<gint32>(notice)));
}
void GtkCompositor::Missed(View& view, VkResult status) {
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
  retry_ = ++view.missed <= VulkanSwapchain::kRetries;
}
bool GtkCompositor::Create(const FlutterBackingStoreConfig& config,
                           FlutterBackingStore* out) {
  auto view = Find(config.view_id);
  if (!view || lost_) return false;
  view->swap->SeeThrough(see_through_);
  VkExtent2D size{static_cast<uint32_t>(config.size.width),
                  static_cast<uint32_t>(config.size.height)};
  VkImage image{};
  VkFormat format{};
  const auto acquiring = lumit::FrameClock::now();
  const auto status = view->swap->Acquire(size, &image, &format);
  if (status != VK_SUCCESS) {
    Missed(*view, status);
    return false;
  }
  if (view->swap->solid() && !solid_) {
    solid_ = true;
    Tell(Notice::kSolid);
  }
  auto* store =
      new Store{std::move(view),
                {sizeof(FlutterVulkanImage), reinterpret_cast<uint64_t>(image),
                 static_cast<uint32_t>(format)}};
  presentation_.Begin(store->batch, acquiring);
  out->type = kFlutterBackingStoreTypeVulkan;
  out->user_data = store;
  out->vulkan.struct_size = sizeof(out->vulkan);
  out->vulkan.image = &store->image;
  out->vulkan.destruction_callback = [](void*) {};
  return true;
}
bool GtkCompositor::Collect(const FlutterBackingStore* out) {
  std::unique_ptr<Store> store(static_cast<Store*>(out->user_data));
  presentation_.End(store->batch);
  if (!store->presented) store->view->swap->Discard();
  return true;
}
bool GtkCompositor::Present(const FlutterPresentViewInfo& info) {
  if (!info.layers_count) return true;
  if (info.layers_count != 1 ||
      info.layers[0]->type != kFlutterLayerContentTypeBackingStore)
    return false;
  auto* store = static_cast<Store*>(info.layers[0]->backing_store->user_data);
  if (!store || store->view != Find(info.view_id)) return false;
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
  if (store->presented)
    store->view->missed = 0;
  else
    Missed(*store->view, status);
  return store->presented;
}
}  // namespace lumit
