#ifndef RUNNER_VIEWER_TEXTURE_BRIDGE_H_
#define RUNNER_VIEWER_TEXTURE_BRIDGE_H_

#include <flutter/method_channel.h>
#include <flutter/plugin_registrar_windows.h>
#include <flutter/standard_method_codec.h>
#include <flutter_windows.h>

#include <cstdint>
#include <set>
#include <memory>

// Registers engine-created shared textures with Flutter and drives their
// frame-available notifications, over the 'lumit/viewer_texture' channel.
class ViewerTextureBridge {
 public:
  // Builds the bridge over the plugin registrar the engine hands out (see
  // FlutterWindow::OnCreate). The registrar and its messenger/texture-registrar
  // must outlive this object; it keeps the registrar wrapper alive itself.
  explicit ViewerTextureBridge(FlutterDesktopPluginRegistrarRef registrar_ref);
  ~ViewerTextureBridge();

  ViewerTextureBridge(const ViewerTextureBridge&) = delete;
  ViewerTextureBridge& operator=(const ViewerTextureBridge&) = delete;

 private:
  void HandleMethodCall(
      const flutter::MethodCall<flutter::EncodableValue>& call,
      std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result);

  int64_t Register(uint64_t handle, uint32_t width, uint32_t height);
  bool MarkFrameAvailable(int64_t texture_id);
  uint64_t Presented(int64_t texture_id) const;
  void Unregister(int64_t texture_id);
  std::unique_ptr<flutter::PluginRegistrarWindows> registrar_;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
  FlutterDesktopPluginRegistrarRef native_registrar_{};
  using RegisterVulkan = bool (*)(FlutterDesktopPluginRegistrarRef,int64_t);
  using MarkVulkan = bool (*)(FlutterDesktopPluginRegistrarRef,int64_t);
  using RemoveVulkan = void (*)(FlutterDesktopPluginRegistrarRef,int64_t);
  RegisterVulkan register_vulkan_{};
  MarkVulkan mark_vulkan_{};
  RemoveVulkan remove_vulkan_{};
  using VulkanReads = uint64_t (*)(uint64_t);
  VulkanReads vulkan_reads_{};
  std::set<int64_t> entries_;
};

#endif  // RUNNER_VIEWER_TEXTURE_BRIDGE_H_
