#include <windows.h>
#include <ole2.h>
#include <shellapi.h>
#include <wrl.h>

#include <desktop_drop/desktop_drop_plugin.h>
#include <flutter/method_channel.h>
#include <flutter/plugin_registrar_windows.h>
#include <flutter/standard_method_codec.h>

namespace {
using flutter::EncodableList;
using flutter::EncodableValue;
using Channel = flutter::MethodChannel<EncodableValue>;
using namespace Microsoft::WRL;

EncodableList FilePaths(IDataObject* data) {
  FORMATETC format{CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};
  STGMEDIUM medium{};
  if (!data || data->QueryGetData(&format) != S_OK ||
      FAILED(data->GetData(&format, &medium))) return {};
  const auto drop = static_cast<HDROP>(medium.hGlobal);
  EncodableList paths;
  const UINT count = DragQueryFileW(drop, 0xffffffff, nullptr, 0);
  for (UINT i = 0; i < count; ++i) {
    const UINT size = DragQueryFileW(drop, i, nullptr, 0);
    if (!size || size > 32767) continue;
    std::wstring path(size + 1, L'\0');
    if (DragQueryFileW(drop, i, path.data(), size + 1) != size) continue;
    const int length = static_cast<int>(size);
    const int bytes = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS,
        path.data(), length, nullptr, 0, nullptr, nullptr);
    if (!bytes) continue;
    std::string utf8(bytes, '\0');
    WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, path.data(), length,
                        utf8.data(), bytes, nullptr, nullptr);
    paths.emplace_back(std::move(utf8));
  }
  ReleaseStgMedium(&medium);
  return paths;
}

class FileDrop final
    : public RuntimeClass<RuntimeClassFlags<ClassicCom>, IDropTarget> {
 public:
  FileDrop(HWND window, flutter::BinaryMessenger* messenger)
      : window_(window), channel_(messenger, "desktop_drop",
                                 &flutter::StandardMethodCodec::GetInstance()) {
    channel_.SetMethodCallHandler([this](const auto& call, auto result) {
      if (call.method_name() == "dragPaths") {
        result->Success(EncodableValue(paths_));
      } else {
        result->NotImplemented();
      }
    });
  }

  ~FileDrop() override { channel_.SetMethodCallHandler(nullptr); }

  HRESULT STDMETHODCALLTYPE DragEnter(IDataObject* data, DWORD, POINTL at,
                                      DWORD* effect) override {
    paths_ = FilePaths(data);
    return Position("entered", at, effect);
  }

  HRESULT STDMETHODCALLTYPE DragOver(DWORD, POINTL at, DWORD* effect) override {
    return Position("updated", at, effect);
  }

  HRESULT STDMETHODCALLTYPE DragLeave() override {
    paths_.clear();
    channel_.InvokeMethod("exited", nullptr);
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE Drop(IDataObject* data, DWORD, POINTL at,
                                 DWORD* effect) override {
    Position("updated", at, effect);
    paths_.clear();
    auto paths = FilePaths(data);
    if (paths.empty()) {
      *effect = DROPEFFECT_NONE;
      return DragLeave();
    }
    channel_.InvokeMethod("performOperation",
                          std::make_unique<EncodableValue>(std::move(paths)));
    return S_OK;
  }

 private:
  HRESULT Position(const char* event, POINTL at, DWORD* effect) {
    *effect &= DROPEFFECT_COPY;
    POINT point{at.x, at.y};
    ScreenToClient(window_, &point);
    channel_.InvokeMethod(event, std::make_unique<EncodableValue>(EncodableList{
        EncodableValue(double(point.x)), EncodableValue(double(point.y))}));
    return S_OK;
  }

  HWND window_;
  Channel channel_;
  EncodableList paths_;
};

class FileDropPlugin final : public flutter::Plugin {
 public:
  explicit FileDropPlugin(flutter::PluginRegistrarWindows* registrar)
      : window_(registrar->GetView()->GetNativeWindow()),
        initialised_(SUCCEEDED(OleInitialize(nullptr))),
        target_(Make<FileDrop>(window_, registrar->messenger())) {
    registered_ = target_ && SUCCEEDED(RegisterDragDrop(window_, target_.Get()));
  }

  ~FileDropPlugin() override {
    if (registered_) RevokeDragDrop(window_);
    target_.Reset();
    if (initialised_) OleUninitialize();
  }

 private:
  HWND window_;
  bool initialised_;
  ComPtr<FileDrop> target_;
  bool registered_;
};
}

void DesktopDropPluginRegisterWithRegistrar(FlutterDesktopPluginRegistrarRef ref) {
  auto* registrar = flutter::PluginRegistrarManager::GetInstance()
                        ->GetRegistrar<flutter::PluginRegistrarWindows>(ref);
  if (registrar->GetView()) {
    registrar->AddPlugin(std::make_unique<FileDropPlugin>(registrar));
  }
}
