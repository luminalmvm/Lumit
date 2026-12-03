#include "include/webview_windows/webview_windows_plugin.h"

#include <WebView2EnvironmentOptions.h>
#include <flutter/method_channel.h>
#include <flutter/plugin_registrar_windows.h>
#include <flutter/standard_method_codec.h>
#include <wil/resource.h>
#include <wrl.h>

#include <algorithm>
#include <cmath>
#include <map>
#include <memory>

#include "util/string_converter.h"
#include "webview.h"

namespace {
using Value = flutter::EncodableValue;
using Map = flutter::EncodableMap;
using Channel = flutter::MethodChannel<Value>;
using Result = std::shared_ptr<flutter::MethodResult<Value>>;
using Microsoft::WRL::Callback;
const Value& field(const Map& args, const char* name) {
  static const Value empty;
  auto it = args.find(Value(name));
  return it == args.end() ? empty : it->second;
}
template <class T>
T get(const Map& args, const char* name, T fallback = {}) {
  if (auto* value = std::get_if<T>(&field(args, name))) return *value;
  return fallback;
}
struct Panel {
  HWND child{};
  wil::com_ptr<ICoreWebView2Controller> controller;
  wil::com_ptr<ICoreWebView2> page;
  std::unique_ptr<Webview> filter;
  ~Panel() {
    filter.reset();
    if (controller) controller->Close();
    if (child) DestroyWindow(child);
  }
  void place(const Map& args) {
    if (!controller) return;
    auto ratio = get<double>(args, "pixelRatio", 1.0);
    auto pixels = [ratio](double value) {
      return static_cast<int>(std::lround(value * ratio));
    };
    const int left = pixels(get<double>(args, "x")),
              top = pixels(get<double>(args, "y"));
    const int w = pixels(get<double>(args, "width")),
              h = pixels(get<double>(args, "height"));
    bool shown = get<bool>(args, "shown") && w > 0 && h > 0;
    if (!shown) {
      controller->put_IsVisible(FALSE);
      ShowWindow(child, SW_HIDE);
      return;
    }
    SetWindowPos(child, HWND_TOP, left, top, w, h, SWP_NOACTIVATE);
    HRGN visible = CreateRectRgn(0, 0, w, h);
    auto cuts = get<std::vector<double>>(args, "cuts");
    for (size_t i = 0; i + 3 < cuts.size(); i += 4) {
      HRGN cut =
          CreateRectRgn(pixels(cuts[i]) - left, pixels(cuts[i + 1]) - top,
                        pixels(cuts[i] + cuts[i + 2]) - left,
                        pixels(cuts[i + 1] + cuts[i + 3]) - top);
      CombineRgn(visible, visible, cut, RGN_DIFF);
      DeleteObject(cut);
    }
    if (!SetWindowRgn(child, visible, TRUE)) DeleteObject(visible);
    if (auto scale = controller.try_query<ICoreWebView2Controller3>()) {
      scale->put_BoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS);
      scale->put_ShouldDetectMonitorScaleChanges(FALSE);
      scale->put_RasterizationScale(ratio * get<double>(args, "scale", 1.0));
    }
    controller->put_Bounds({0, 0, w, h});
    EnableWindow(child, get<bool>(args, "input", true));
    controller->put_IsVisible(TRUE);
    ShowWindow(child, SW_SHOWNOACTIVATE);
  }
  void picture(Result result) {
    wil::com_ptr<IStream> stream;
    if (!page || FAILED(CreateStreamOnHGlobal(nullptr, TRUE, stream.put()))) {
      result->Success();
      return;
    }
    auto hr = page->CapturePreview(
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, stream.get(),
        Callback<ICoreWebView2CapturePreviewCompletedHandler>(
            [result, stream](HRESULT status) -> HRESULT {
              STATSTG stat{};
              ULONG got{};
              if (SUCCEEDED(status) &&
                  SUCCEEDED(stream->Stat(&stat, STATFLAG_NONAME)) &&
                  stat.cbSize.QuadPart > 0 &&
                  stat.cbSize.QuadPart <= 128ULL * 1024 * 1024 &&
                  SUCCEEDED(stream->Seek({}, STREAM_SEEK_SET, nullptr))) {
                std::vector<uint8_t> bytes(stat.cbSize.LowPart);
                if (SUCCEEDED(stream->Read(bytes.data(),
                                           static_cast<ULONG>(bytes.size()),
                                           &got)) &&
                    got == bytes.size()) {
                  result->Success(
                      Value(Map{{Value("png"), Value(std::move(bytes))}}));
                  return S_OK;
                }
              }
              result->Success();
              return S_OK;
            })
            .Get());
    if (FAILED(hr)) result->Success();
  }
};
class ExtensionViews : public flutter::Plugin {
 public:
  explicit ExtensionViews(flutter::PluginRegistrarWindows* registrar)
      : parent_(registrar->GetView()->GetNativeWindow()),
        channel_(std::make_shared<Channel>(
            registrar->messenger(), "lumit/extension_views",
            &flutter::StandardMethodCodec::GetInstance())) {
    channel_->SetMethodCallHandler([this](const auto& call, auto result) {
      handle(call, std::move(result));
    });
  }
  // The registrar destroys us during engine shutdown, after its messenger
  // disconnects. Expire the browser callbacks before the panels close.
  ~ExtensionViews() override { channel_.reset(); }

 private:
  HWND parent_;
  std::shared_ptr<Channel> channel_;
  std::map<int, std::shared_ptr<Panel>> panels_;
  void handle(const flutter::MethodCall<Value>& call, Result result) {
    const auto& method = call.method_name();
    if (method == "unfocus") {
      HWND focused = GetFocus();
      for (const auto& item : panels_) {
        auto child = item.second->child;
        if (child == focused || IsChild(child, focused)) {
          SetFocus(parent_);
          break;
        }
      }
      result->Success();
      return;
    }
    const auto* args =
        call.arguments() ? std::get_if<Map>(call.arguments()) : nullptr;
    if (!args) {
      result->Error("arguments", "Missing panel arguments");
      return;
    }
    const auto id = get<int32_t>(*args, "view");
    if (method == "create") {
      create(id, *args, result);
      return;
    }
    auto pos = panels_.find(id);
    if (pos == panels_.end()) {
      result->Success();
      return;
    }
    auto& p = *pos->second;
    if (method == "dispose")
      panels_.erase(pos);
    else if (method == "place")
      p.place(*args);
    else if (method == "picture") {
      p.picture(result);
      return;
    } else if (method == "run" && p.page)
      p.page->ExecuteScript(
          util::Utf16FromUtf8(get<std::string>(*args, "script")).c_str(),
          nullptr);
    else if (method == "load" && p.page)
      p.page->Navigate(
          util::Utf16FromUtf8(get<std::string>(*args, "url")).c_str());
    else {
      result->NotImplemented();
      return;
    }
    result->Success();
  }
  void create(int id, const Map& args, Result result) {
    auto panel = std::make_shared<Panel>();
    panel->child = CreateWindowExW(
        0, L"STATIC", L"", WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0,
        1, 1, parent_, nullptr, GetModuleHandleW(nullptr), nullptr);
    if (!panel->child) {
      result->Error("panel", "Cannot create browser child window");
      return;
    }
    panels_[id] = panel;
    auto options = Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
    std::wstring flags =
        L"--use-gl=angle --use-angle=vulkan --enable-features=Vulkan "
        L"--use-vulkan=native";
    const int port = get<int32_t>(args, "port");
    if (port > 1023 && port < 65536)
      flags += L" --remote-debugging-port=" + std::to_wstring(port);
    options->put_AdditionalBrowserArguments(flags.c_str());
    auto done = [result](HRESULT hr) {
      if (FAILED(hr))
        result->Error("webview", "Could not initialize extension browser",
                      Value(static_cast<int32_t>(hr)));
    };
    std::weak_ptr<Panel> weak = panel;
    std::weak_ptr<Channel> channel = channel_;
    auto callback = Callback<
        ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
        [=](HRESULT status, ICoreWebView2Controller* ctrl) -> HRESULT {
          auto p = weak.lock();
          if (!p || FAILED(status) || !ctrl) {
            done(FAILED(status) ? status : E_ABORT);
            return S_OK;
          }
          p->controller = ctrl;
          ctrl->put_IsVisible(FALSE);
          if (FAILED(ctrl->get_CoreWebView2(p->page.put()))) {
            done(E_FAIL);
            return S_OK;
          }
          std::vector<std::string> hosts;
          for (const auto& item : get<flutter::EncodableList>(args, "hosts"))
            if (auto host = std::get_if<std::string>(&item))
              hosts.push_back(*host);
          const auto origin = get<std::string>(args, "origin");
          p->filter = std::make_unique<Webview>(p->page.get());
          if (!origin.starts_with("https://") ||
              !p->filter->LimitRequests(origin.substr(8),
                                        get<std::string>(args, "folder"), hosts,
                                        get<std::string>(args, "policy"))) {
            done(E_FAIL);
            return S_OK;
          }
          wil::com_ptr<ICoreWebView2Settings> settings;
          if (SUCCEEDED(p->page->get_Settings(settings.put()))) {
            settings->put_IsStatusBarEnabled(FALSE);
            settings->put_AreDefaultContextMenusEnabled(FALSE);
            settings->put_AreDevToolsEnabled(get<bool>(args, "inspect"));
          }
          EventRegistrationToken token{};
          p->page->add_NewWindowRequested(
              Callback<ICoreWebView2NewWindowRequestedEventHandler>(
                  [](ICoreWebView2*,
                     ICoreWebView2NewWindowRequestedEventArgs* e) {
                    return e->put_Handled(TRUE);
                  })
                  .Get(),
              &token);
          p->page->add_PermissionRequested(
              Callback<ICoreWebView2PermissionRequestedEventHandler>(
                  [](ICoreWebView2*,
                     ICoreWebView2PermissionRequestedEventArgs* e) {
                    return e->put_State(COREWEBVIEW2_PERMISSION_STATE_DENY);
                  })
                  .Get(),
              &token);
          p->page->add_WebMessageReceived(
              Callback<ICoreWebView2WebMessageReceivedEventHandler>(
                  [id, origin, channel](
                      ICoreWebView2*,
                      ICoreWebView2WebMessageReceivedEventArgs* e) -> HRESULT {
                    wil::unique_cotaskmem_string src, text;
                    if (auto c = channel.lock();
                        c && SUCCEEDED(e->get_Source(&src)) && src &&
                        util::Utf8FromUtf16(src.get()).starts_with(origin +
                                                                   "/") &&
                        SUCCEEDED(e->TryGetWebMessageAsString(&text)) && text)
                      c->InvokeMethod(
                          "message",
                          std::make_unique<Value>(
                              Map{{Value("view"), Value(id)},
                                  {Value("text"),
                                   Value(util::Utf8FromUtf16(text.get()))}}));
                    return S_OK;
                  })
                  .Get(),
              &token);
          p->page->add_SourceChanged(
              Callback<ICoreWebView2SourceChangedEventHandler>(
                  [id, channel](
                      ICoreWebView2* v,
                      ICoreWebView2SourceChangedEventArgs*) -> HRESULT {
                    wil::unique_cotaskmem_string url;
                    if (auto c = channel.lock();
                        c && SUCCEEDED(v->get_Source(&url)) && url)
                      c->InvokeMethod(
                          "url", std::make_unique<Value>(Map{
                                     {Value("view"), Value(id)},
                                     {Value("url"),
                                      Value(util::Utf8FromUtf16(url.get()))}}));
                    return S_OK;
                  })
                  .Get(),
              &token);
          done(p->page->AddScriptToExecuteOnDocumentCreated(
              util::Utf16FromUtf8(get<std::string>(args, "bootstrap")).c_str(),
              Callback<
                  ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler>(
                  [result, done](HRESULT s, LPCWSTR) -> HRESULT {
                    if (SUCCEEDED(s))
                      result->Success();
                    else
                      done(s);
                    return S_OK;
                  })
                  .Get()));
          return S_OK;
        });
    done(CreateCoreWebView2EnvironmentWithOptions(
        nullptr, util::Utf16FromUtf8(get<std::string>(args, "data")).c_str(),
        options.Get(),
        Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(
            [weak, callback, done](HRESULT status,
                                   ICoreWebView2Environment* env) -> HRESULT {
              auto p = weak.lock();
              if (!p || FAILED(status) || !env) {
                done(FAILED(status) ? status : E_ABORT);
                return S_OK;
              }
              done(env->CreateCoreWebView2Controller(p->child, callback.Get()));
              return S_OK;
            })
            .Get()));
  }
};
}  // namespace
void WebviewWindowsPluginRegisterWithRegistrar(
    FlutterDesktopPluginRegistrarRef ref) {
  auto registrar = flutter::PluginRegistrarManager::GetInstance()
                       ->GetRegistrar<flutter::PluginRegistrarWindows>(ref);
  registrar->AddPlugin(std::make_unique<ExtensionViews>(registrar));
}
