#include "viewer_texture_bridge.h"

#include <memory>
#include <string>
#include <utility>
#include <variant>

namespace {

// Read a 64-bit unsigned value out of a method-call argument map. The standard
// codec encodes a Dart int as int32 when it fits and int64 otherwise, so both
// must be accepted — a shared-texture NT handle is a 64-bit pointer value, while
// width/height arrive as int32.
uint64_t GetU64(const flutter::EncodableMap* map, const char* key) {
  if (map == nullptr) {
    return 0;
  }
  auto it = map->find(flutter::EncodableValue(std::string(key)));
  if (it == map->end()) {
    return 0;
  }
  const flutter::EncodableValue& value = it->second;
  if (const auto* v64 = std::get_if<int64_t>(&value)) {
    return static_cast<uint64_t>(*v64);
  }
  if (const auto* v32 = std::get_if<int32_t>(&value)) {
    // Via uint32_t so a large width/height is not sign-extended.
    return static_cast<uint64_t>(static_cast<uint32_t>(*v32));
  }
  return 0;
}

}  // namespace

ViewerTextureBridge::ViewerTextureBridge(
    FlutterDesktopPluginRegistrarRef registrar_ref)
    : registrar_(
          std::make_unique<flutter::PluginRegistrarWindows>(registrar_ref)) {
  channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      registrar_->messenger(), "lumit/viewer_texture",
      &flutter::StandardMethodCodec::GetInstance());
  native_registrar_ = registrar_ref;
  if (auto engine = GetModuleHandleW(L"flutter_windows.dll")) {
    register_vulkan_ = reinterpret_cast<RegisterVulkan>(
        GetProcAddress(engine, "FlutterDesktopVulkanViewerRegister"));
    mark_vulkan_ = reinterpret_cast<MarkVulkan>(
        GetProcAddress(engine, "FlutterDesktopVulkanViewerMark"));
    remove_vulkan_ = reinterpret_cast<RemoveVulkan>(
        GetProcAddress(engine, "FlutterDesktopVulkanViewerUnregister"));
    if (auto bridge = GetModuleHandleW(L"lumit_bridge.dll"))
      vulkan_reads_ = reinterpret_cast<VulkanReads>(
          GetProcAddress(bridge, "lumit_vulkan_frame_reads"));
  }
  channel_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& call,
             std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
                 result) { HandleMethodCall(call, std::move(result)); });
}

ViewerTextureBridge::~ViewerTextureBridge() {
  while (!entries_.empty()) Unregister(*entries_.begin());
}

void ViewerTextureBridge::HandleMethodCall(
    const flutter::MethodCall<flutter::EncodableValue>& call,
    std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
  const auto* args = std::get_if<flutter::EncodableMap>(call.arguments());

  if (call.method_name() == "register") {
    const uint64_t handle = GetU64(args, "handle");
    const uint32_t width = static_cast<uint32_t>(GetU64(args, "width"));
    const uint32_t height = static_cast<uint32_t>(GetU64(args, "height"));
    if (handle == 0 || width == 0 || height == 0) {
      result->Error("bad_args", "register needs handle, width and height");
      return;
    }
    const int64_t id = Register(handle, width, height);
    if (id == 0) {
      result->Error("register_failed", "could not register the shared texture");
      return;
    }
    result->Success(flutter::EncodableValue(id));
    return;
  }

  if (call.method_name() == "presented") {
    const auto id = static_cast<int64_t>(GetU64(args, "textureId"));
    result->Success(
        flutter::EncodableValue(static_cast<int64_t>(Presented(id))));
    return;
  }

  if (call.method_name() == "frameReady") {
    const int64_t id = static_cast<int64_t>(GetU64(args, "textureId"));
    MarkFrameAvailable(id);
    // Answer with how many times Flutter has actually drawn this texture, so
    // the caller can tell "registered and working" from "registered and
    // silently never drawn" — the two look identical otherwise.
    result->Success(
        flutter::EncodableValue(static_cast<int64_t>(Presented(id))));
    return;
  }

  if (call.method_name() == "unregister") {
    const int64_t id = static_cast<int64_t>(GetU64(args, "textureId"));
    Unregister(id);
    result->Success();
    return;
  }

  result->NotImplemented();
}

int64_t ViewerTextureBridge::Register(uint64_t handle, uint32_t width,
                                      uint32_t height) {
  const auto token = static_cast<int64_t>(handle);
  if (!width || !height || !register_vulkan_ || !mark_vulkan_ || !remove_vulkan_ ||
      !vulkan_reads_ || !register_vulkan_(native_registrar_, token)) return -1;
  entries_.insert(token);
  return token;
}

bool ViewerTextureBridge::MarkFrameAvailable(int64_t id) {
  return entries_.count(id) && mark_vulkan_(native_registrar_, id);
}

uint64_t ViewerTextureBridge::Presented(int64_t id) const {
  return entries_.count(id) ? vulkan_reads_(static_cast<uint64_t>(id)) : 0;
}

void ViewerTextureBridge::Unregister(int64_t id) {
  if (entries_.erase(id)) remove_vulkan_(native_registrar_, id);
}
