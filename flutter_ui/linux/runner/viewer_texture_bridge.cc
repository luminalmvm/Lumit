#include "viewer_texture_bridge.h"

#include <dlfcn.h>

#include <cstdint>

namespace {
// The operations are listed in native/vulkan/flutter-desktop.patch.
using Viewer = gboolean (*)(FlEngine*, int, int64_t, uint64_t*);
Viewer Find() {
  static const auto found =
      reinterpret_cast<Viewer>(dlsym(RTLD_DEFAULT, "fl_desktop_vulkan_viewer"));
  return found;
}
struct ViewerBridge {
  FlEngine* engine;
  Viewer viewer;
};
int64_t GetInt(FlValue* args, const char* key, int64_t fallback) {
  if (args == nullptr || fl_value_get_type(args) != FL_VALUE_TYPE_MAP) {
    return fallback;
  }
  FlValue* v = fl_value_lookup_string(args, key);
  if (v == nullptr || fl_value_get_type(v) != FL_VALUE_TYPE_INT) {
    return fallback;
  }
  return fl_value_get_int(v);
}

void OnMethod(FlMethodChannel*, FlMethodCall* call, gpointer user_data) {
  auto* bridge = static_cast<ViewerBridge*>(user_data);
  const gchar* method = fl_method_call_get_name(call);
  FlValue* args = fl_method_call_get_args(call);
  if (g_strcmp0(method, "displayGpu") == 0) {
    fl_method_call_respond_success(call, nullptr, nullptr);
    return;
  }
  const bool registering = g_strcmp0(method, "register") == 0;
  const bool marking = g_strcmp0(method, "frameReady") == 0;
  if (registering || marking || g_strcmp0(method, "unregister") == 0) {
    const auto id = GetInt(args, registering ? "handle" : "textureId", 0);
    uint64_t reads = 0;
    if (!id || !bridge->viewer ||
        !bridge->viewer(bridge->engine,
                        registering ? 0
                        : marking   ? 1
                                    : 2,
                        id, &reads)) {
      fl_method_call_respond_error(call, "viewer_unavailable",
                                   "Vulkan viewer image unavailable", nullptr,
                                   nullptr);
      return;
    }
    g_autoptr(FlValue) result = registering ? fl_value_new_int(id)
                                : marking   ? fl_value_new_int(reads)
                                            : nullptr;
    fl_method_call_respond_success(call, result, nullptr);
    return;
  }
  fl_method_call_respond_not_implemented(call, nullptr);
}
}  // namespace

void viewer_texture_bridge_register(FlEngine* engine) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  g_autoptr(FlMethodChannel) channel =
      fl_method_channel_new(fl_engine_get_binary_messenger(engine),
                            "lumit/viewer_texture", FL_METHOD_CODEC(codec));
  auto* bridge = new ViewerBridge{engine, Find()};
  fl_method_channel_set_method_call_handler(
      channel, OnMethod, bridge,
      [](gpointer data) { delete static_cast<ViewerBridge*>(data); });
}

gboolean viewer_texture_bridge_ready(FlEngine* engine) {
  return Find() != nullptr && Find()(engine, 3, 0, nullptr);
}

void viewer_texture_bridge_see_through(FlEngine* engine, gboolean on) {
  if (Find() != nullptr) {
    Find()(engine, 4, on, nullptr);
  }
}
