#include <desktop_drop/desktop_drop_plugin.h>
#include <gtk/gtk.h>

namespace {

struct Drag {
  FlMethodChannel* channel;
  GdkDragContext* active = nullptr;
  FlValue* paths = nullptr;
  FlMethodCall* waiting = nullptr;
  guint leaving = 0;
  bool dropping = false;
  guint32 time = 0;

  void send(const char* method, FlValue* value) {
    fl_method_channel_invoke_method(channel, method, value, nullptr, nullptr, nullptr);
  }

  void reply() {
    if (!waiting) return;
    fl_method_call_respond_success(waiting, paths, nullptr);
    g_clear_object(&waiting);
  }

  void stay() {
    if (leaving) g_source_remove(leaving);
    leaving = 0;
  }

  void clear() {
    stay();
    g_clear_pointer(&paths, fl_value_unref);
    reply();
    g_clear_object(&active);
    dropping = false;
  }

  void finish() {
    if (!dropping || !paths) return;
    const bool success = fl_value_get_length(paths) > 0;
    send(success ? "performOperation" : "exited", success ? paths : nullptr);
    gtk_drag_finish(active, success, FALSE, time);
    clear();
  }

  ~Drag() {
    fl_method_channel_set_method_call_handler(channel, nullptr, nullptr, nullptr);
    clear();
    g_object_unref(channel);
  }
};

void request(FlMethodChannel*, FlMethodCall* call, gpointer data) {
  auto* drag = static_cast<Drag*>(data);
  if (!g_str_equal(fl_method_call_get_name(call), "dragPaths")) {
    fl_method_call_respond_not_implemented(call, nullptr);
  } else if (drag->paths || !drag->active) {
    fl_method_call_respond_success(call, drag->paths, nullptr);
  } else {
    drag->reply();
    drag->waiting = FL_METHOD_CALL(g_object_ref(call));
  }
}

gboolean motion(GtkWidget* view, GdkDragContext* context, gint x, gint y,
                guint time, Drag* drag) {
  auto target = gtk_drag_dest_find_target(view, context, nullptr);
  if (target == GDK_NONE) return FALSE;
  drag->stay();
  const bool fresh = drag->active != context;
  if (fresh) {
    drag->clear();
    drag->active = GDK_DRAG_CONTEXT(g_object_ref(context));
  }
  double point[] = {static_cast<double>(x), static_cast<double>(y)};
  g_autoptr(FlValue) position = fl_value_new_float_list(point, 2);
  drag->send(fresh ? "entered" : "updated", position);
  if (fresh) gtk_drag_get_data(view, context, target, time);
  return TRUE;
}

void received(GtkWidget*, GdkDragContext* context, gint, gint,
              GtkSelectionData* selection, guint, guint, Drag* drag) {
  if (drag->active != context || drag->paths) return;
  drag->paths = fl_value_new_list();
  g_auto(GStrv) uris = gtk_selection_data_get_uris(selection);
  for (auto** uri = uris; uri && *uri; ++uri) {
    g_autofree char* path = g_filename_from_uri(*uri, nullptr, nullptr);
    if (path) fl_value_append_take(drag->paths, fl_value_new_string(path));
  }
  drag->reply();
  drag->finish();
}

gboolean drop(GtkWidget* view, GdkDragContext* context, gint x, gint y,
              guint time, Drag* drag) {
  if (!motion(view, context, x, y, time, drag)) return FALSE;
  drag->dropping = true;
  drag->time = time;
  if (drag->paths && fl_value_get_length(drag->paths) == 0) {
    g_clear_pointer(&drag->paths, fl_value_unref);
    gtk_drag_get_data(view, context, gtk_drag_dest_find_target(view, context, nullptr), time);
  } else {
    drag->finish();
  }
  return TRUE;
}

void leave(GtkWidget*, GdkDragContext* context, guint, Drag* drag) {
  if (context != drag->active || drag->dropping || drag->leaving) return;
  drag->leaving = g_idle_add([](gpointer data) -> gboolean {
    auto* drag = static_cast<Drag*>(data);
    drag->leaving = 0;
    drag->send("exited", nullptr);
    drag->clear();
    return G_SOURCE_REMOVE;
  }, drag);
}

}

void desktop_drop_plugin_register_with_registrar(FlPluginRegistrar* registrar) {
  auto* view = GTK_WIDGET(fl_plugin_registrar_get_view(registrar));
  if (!view) return;
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  auto* drag = new Drag{fl_method_channel_new(
      fl_plugin_registrar_get_messenger(registrar), "desktop_drop", FL_METHOD_CODEC(codec))};
  fl_method_channel_set_method_call_handler(drag->channel, request, drag, nullptr);
  g_object_set_data_full(G_OBJECT(view), "lumit-files", drag,
                         [](gpointer data) { delete static_cast<Drag*>(data); });
  GtkTargetEntry files = {const_cast<gchar*>("text/uri-list"), 0, 0};
  gtk_drag_dest_set(view, GTK_DEST_DEFAULT_MOTION, &files, 1, GDK_ACTION_COPY);
  g_signal_connect(view, "drag-motion", G_CALLBACK(motion), drag);
  g_signal_connect(view, "drag-leave", G_CALLBACK(leave), drag);
  g_signal_connect(view, "drag-drop", G_CALLBACK(drop), drag);
  g_signal_connect(view, "drag-data-received", G_CALLBACK(received), drag);
}
