#include <vulkan/vulkan.h>

#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <thread>
#include <vector>

#include "flutter_embedder.h"
#include "native_surface.h"
#include "swapchain.h"

#define VK_OK(call)                                         \
  do {                                                      \
    VkResult result = (call);                               \
    if (result != VK_SUCCESS) {                             \
      std::fprintf(stderr, "%s: %d\n", #call, int(result)); \
      std::exit(2);                                         \
    }                                                       \
  } while (0)
struct Host {
  std::atomic_int frames{0};
  std::mutex mutex;
  std::multimap<uint64_t, FlutterTask> tasks;
  std::thread::id main_thread = std::this_thread::get_id();
  std::unique_ptr<lumit::VulkanSwapchain> swap;
};
int main(int argc, char** argv) {
  if (argc != 3) return 1;
  Host host;
  VkApplicationInfo app{VK_STRUCTURE_TYPE_APPLICATION_INFO};
  app.apiVersion = VK_API_VERSION_1_2;
  VkInstanceCreateInfo ci{VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};
  NativeSurface native;
  const char* extensions[] = {VK_KHR_SURFACE_EXTENSION_NAME, native.ext};
  ci.enabledExtensionCount = 2;
  ci.ppEnabledExtensionNames = extensions;
  ci.pApplicationInfo = &app;
  VkInstance instance{};
  VK_OK(vkCreateInstance(&ci, nullptr, &instance));
  uint32_t count = 0;
  VK_OK(vkEnumeratePhysicalDevices(instance, &count, nullptr));
  if (!count) return 2;
  std::vector<VkPhysicalDevice> adapters(count);
  VK_OK(vkEnumeratePhysicalDevices(instance, &count, adapters.data()));
  VkPhysicalDevice physical = adapters.front();
  VkPhysicalDeviceProperties props{};
  vkGetPhysicalDeviceProperties(physical, &props);
  std::fprintf(stderr, "adapter %s\n", props.deviceName);
  vkGetPhysicalDeviceQueueFamilyProperties(physical, &count, nullptr);
  std::vector<VkQueueFamilyProperties> families(count);
  vkGetPhysicalDeviceQueueFamilyProperties(physical, &count, families.data());
  uint32_t family = 0;
  while (family < count &&
         !(families[family].queueFlags & VK_QUEUE_GRAPHICS_BIT))
    ++family;
  if (family == count) return 2;
  float priority = 1.0f;
  VkDeviceQueueCreateInfo qci{VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
  qci.queueFamilyIndex = family;
  qci.queueCount = 1;
  qci.pQueuePriorities = &priority;
  VkDeviceCreateInfo dci{VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};
  dci.queueCreateInfoCount = 1;
  dci.pQueueCreateInfos = &qci;
  const char* dext = VK_KHR_SWAPCHAIN_EXTENSION_NAME;
  dci.ppEnabledExtensionNames = &dext;
  dci.enabledExtensionCount = 1;
  VkSurfaceKHR surface{};
  VK_OK(native.create(instance, &surface));
  VkBool32 supported = false;
  VK_OK(vkGetPhysicalDeviceSurfaceSupportKHR(physical, family, surface,
                                             &supported));
  if (!supported) return 2;
  VkDevice device{};
  VK_OK(vkCreateDevice(physical, &dci, nullptr, &device));
  VkQueue queue{};
  vkGetDeviceQueue(device, family, 0, &queue);
  lumit::VulkanDispatch dispatch;
  if (!dispatch.Load(instance, device, vkGetInstanceProcAddr)) return 3;
  host.swap = std::make_unique<lumit::VulkanSwapchain>(
      dispatch, physical, device, family, queue, surface);
  FlutterRendererConfig renderer{};
  renderer.type = kVulkan;
  auto& v = renderer.vulkan;
  v.struct_size = sizeof(v);
  v.version = app.apiVersion;
  v.instance = instance;
  v.physical_device = physical;
  v.device = device;
  v.queue = queue;
  v.queue_family_index = family;
  v.get_instance_proc_address_callback = [](void*, void* inst,
                                            const char* name) -> void* {
    return reinterpret_cast<void*>(
        vkGetInstanceProcAddr(static_cast<VkInstance>(inst), name));
  };
  v.get_next_image_callback =
      [](void* data, const FlutterFrameInfo* info) -> FlutterVulkanImage {
    VkImage image{};
    VkFormat format{};
    const auto status = static_cast<Host*>(data)->swap->Acquire(
        {uint32_t(info->size.width), uint32_t(info->size.height)}, &image,
        &format);
    if (status != VK_SUCCESS) {
      std::fprintf(stderr, "acquire %d for %u x %u\n", status, info->size.width,
                   info->size.height);
      return {};
    }
    return {sizeof(FlutterVulkanImage), reinterpret_cast<uint64_t>(image),
            uint32_t(format)};
  };
  v.enabled_instance_extensions = extensions;
  v.enabled_instance_extension_count = 2;
  v.enabled_device_extensions = &dext;
  v.enabled_device_extension_count = 1;
  v.present_image_callback = [](void* data,
                                const FlutterVulkanImage* image) -> bool {
    auto& h = *static_cast<Host*>(data);
    const auto result =
        h.swap->Present(reinterpret_cast<VkImage>(image->image));
    if (result != VK_SUCCESS && result != VK_SUBOPTIMAL_KHR) {
      std::fprintf(stderr, "present error %d\n", result);
      return false;
    }
    ++h.frames;
    return true;
  };
  FlutterTaskRunnerDescription runner{};
  runner.struct_size = sizeof(runner);
  runner.user_data = &host;
  runner.identifier = 1;
  runner.runs_task_on_current_thread_callback = [](void* p) {
    return static_cast<Host*>(p)->main_thread == std::this_thread::get_id();
  };
  runner.post_task_callback = [](FlutterTask t, uint64_t when, void* p) {
    auto& h = *static_cast<Host*>(p);
    std::lock_guard<std::mutex> l(h.mutex);
    h.tasks.emplace(when, t);
  };
  FlutterCustomTaskRunners runners{};
  runners.struct_size = sizeof(runners);
  runners.platform_task_runner = &runner;
  FlutterProjectArgs args{};
  args.struct_size = sizeof(args);
  args.assets_path = argv[1];
  args.icu_data_path = argv[2];
  args.custom_task_runners = &runners;
  const char* flags[] = {"lumit-vk-probe", "--disable-vm-service",
                         "--no-enable-impeller"};
  args.command_line_argv = flags;
  args.command_line_argc = 3;
  args.shutdown_dart_vm_when_done = true;
  FlutterEngine engine{};
  auto status = FlutterEngineRun(FLUTTER_ENGINE_VERSION, &renderer, &args,
                                 &host, &engine);
  std::fprintf(stderr, "FlutterEngineRun %d\n", int(status));
  if (status != kSuccess) return 3;
  FlutterWindowMetricsEvent metrics{};
  metrics.struct_size = sizeof(metrics);
  metrics.width = 64;
  metrics.height = 64;
  metrics.pixel_ratio = 1.0;
  if (FlutterEngineSendWindowMetricsEvent(engine, &metrics) != kSuccess)
    return 3;
  auto end = std::chrono::steady_clock::now() + std::chrono::seconds(12);
  bool resized = false;
  while (host.frames < 64 && std::chrono::steady_clock::now() < end) {
    native.events();
    if (host.frames >= 24 && !resized) {
      native.resize();
      metrics.width = 128;
      FlutterEngineSendWindowMetricsEvent(engine, &metrics);
      resized = true;
    }
    FlutterTask task{};
    bool ready = false;
    {
      std::lock_guard<std::mutex> l(host.mutex);
      auto i = host.tasks.begin();
      if (i != host.tasks.end() && i->first <= FlutterEngineGetCurrentTime()) {
        task = i->second;
        host.tasks.erase(i);
        ready = true;
      }
    }
    if (ready)
      FlutterEngineRunTask(engine, &task);
    else
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  const auto closed = FlutterEngineShutdown(engine);
  host.swap.reset();
  vkDestroyDevice(device, nullptr);
  native.release(instance, surface);
  vkDestroyInstance(instance, nullptr);
  std::printf("%d Flutter Vulkan WSI presentations, resize %s\n",
              int(host.frames), resized ? "yes" : "no");
  return closed == kSuccess && resized && host.frames >= 64 ? 0 : 5;
}
