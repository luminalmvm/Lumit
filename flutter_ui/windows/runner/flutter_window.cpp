#include "flutter_window.h"

#include <flutter/method_channel.h>
#include <flutter/method_result_functions.h>
#include <flutter/standard_method_codec.h>
#include <flutter_windows.h>
#include <shlobj.h>
#include <wrl/client.h>

#include <algorithm>
#include <cstring>
#include <filesystem>
#include <optional>
#include <string>
#include <thread>
#include <variant>

#include "backdrop.h"
#include "floating_windows.h"
#include "flutter/generated_plugin_registrant.h"
#include "notify.h"
#include "resource.h"
#include "utils.h"

namespace {

// Put on the window while Lumit is kept running in the background, which is
// what a second start looks for (ForwardToOpenLumit).
constexpr wchar_t kKeepRunningProp[] = L"LumitKeepRunning";

// Put on every Lumit's window. A start asked to install an extension package
// looks for this one, so the package goes to the Lumit already open.
constexpr wchar_t kOpenProp[] = L"LumitOpen";

// What the tray icon sends the window when it is clicked.
constexpr UINT kTrayMessage = WM_APP + 1;

// Marks a WM_COPYDATA as a second start's arguments.
constexpr ULONG_PTR kOpenAskedCopy = 0x4C554D54;

// This executable's full path.
std::wstring ExePath() {
  std::wstring path(32768, L'\0');
  path.resize(::GetModuleFileNameW(nullptr, path.data(),
                                   static_cast<DWORD>(path.size())));
  return path;
}

// The file |process| was started from, as Windows keeps it. A subst drive
// reads as the folder behind it, so two starts from one file always agree.
std::wstring ProcessPath(HANDLE process) {
  std::wstring path(32768, L'\0');
  DWORD size = static_cast<DWORD>(path.size());
  const bool read =
      ::QueryFullProcessImageNameW(process, 0, path.data(), &size);
  path.resize(read ? size : 0);
  return path;
}

// Start Lumit in the tray when the person signs in, with a Run value of this
// executable and --background, or stop doing so.
void SetOpenAtSignIn(bool on) {
  constexpr wchar_t kRun[] = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
  if (!on) {
    ::RegDeleteKeyValueW(HKEY_CURRENT_USER, kRun, L"Lumit");
    return;
  }
  const std::wstring line = L"\"" + ExePath() + L"\" --background";
  ::RegSetKeyValueW(HKEY_CURRENT_USER, kRun, L"Lumit", REG_SZ, line.c_str(),
                    static_cast<DWORD>((line.size() + 1) * sizeof(wchar_t)));
}

std::wstring Utf16FromUtf8(const std::string& text) {
  const int length = ::MultiByteToWideChar(
      CP_UTF8, 0, text.data(), static_cast<int>(text.size()), nullptr, 0);
  std::wstring wide(static_cast<size_t>(length > 0 ? length : 0), L'\0');
  ::MultiByteToWideChar(CP_UTF8, 0, text.data(), static_cast<int>(text.size()),
                        wide.data(), length);
  return wide;
}

// The window is invisible until Flutter's first frame arrives, and a start-up
// which never gets that far would leave no window to close. So the first frame
// is given this long, and then the window is shown anyway. Ten seconds rather
// than one or two: a genuinely slow first start must not be interrupted by its
// own safety net.
constexpr UINT_PTR kShowAnywayTimer = 1;
constexpr UINT kShowAnywayAfterMs = 10000;

// How long Dart is given to name the open project before Lumit reopens
// without one (GraphicsLost).
constexpr UINT_PTR kReopenTimer = 2;
constexpr UINT kReopenAfterMs = 3000;

// Displays come and go in bursts (a monitor waking, a dock plugged in), so
// Dart is told once they have settled.
constexpr UINT_PTR kDisplaysTimer = 3;
constexpr UINT kDisplaysAfterMs = 500;

// A rectangle Dart sent as [x, y, width, height], or false for anything else.
bool RectArgument(const flutter::EncodableMap& args, const char* key,
                  RECT* out) {
  auto found = args.find(flutter::EncodableValue(key));
  if (found == args.end()) {
    return false;
  }
  const auto* list = std::get_if<flutter::EncodableList>(&found->second);
  if (list == nullptr || list->size() != 4) {
    return false;
  }
  double v[4];
  for (size_t i = 0; i < 4; i++) {
    if (const auto* d = std::get_if<double>(&(*list)[i])) {
      v[i] = *d;
    } else if (const auto* i32 = std::get_if<int32_t>(&(*list)[i])) {
      v[i] = *i32;
    } else if (const auto* i64 = std::get_if<int64_t>(&(*list)[i])) {
      v[i] = static_cast<double>(*i64);
    } else {
      return false;
    }
  }
  *out = RECT{static_cast<LONG>(v[0]), static_cast<LONG>(v[1]),
              static_cast<LONG>(v[0] + v[2]), static_cast<LONG>(v[1] + v[3])};
  return out->right > out->left && out->bottom > out->top;
}

bool BoolArgument(const flutter::EncodableMap& args, const char* key) {
  auto found = args.find(flutter::EncodableValue(key));
  const bool* value = found == args.end() ? nullptr
                                          : std::get_if<bool>(&found->second);
  return value && *value;
}

// The Start menu and a pinned taskbar button draw a shortcut's icon, not the
// window's. So every shortcut that starts this executable is given |icon| as
// its picture, or the executable's own when |icon| is empty.
//
// Explorer is then told each one changed, whether it did or not. It keeps the
// picture it drew first, and an update that swaps the executable's icon (a
// stable release for a nightly, or back) is otherwise not noticed for weeks.
void RefreshShortcutIcons(const std::wstring& icon) {
  wchar_t exe[MAX_PATH];
  if (::GetModuleFileNameW(nullptr, exe, MAX_PATH) == 0) {
    return;
  }
  // Up to and including the last backslash: the folder Lumit is installed in.
  const size_t home = std::wstring(exe).find_last_of(L'\\') + 1;
  // The Start menu's own folder, and the one that holds what is pinned to the
  // taskbar and to Start.
  for (const KNOWNFOLDERID& id : {FOLDERID_Programs, FOLDERID_UserPinned}) {
    wchar_t* folder = nullptr;
    if (FAILED(::SHGetKnownFolderPath(id, 0, nullptr, &folder))) {
      continue;
    }
    std::error_code error;
    for (std::filesystem::recursive_directory_iterator entry(folder, error),
         end;
         !error && entry != end; entry.increment(error)) {
      const std::wstring path = entry->path().wstring();
      if (_wcsicmp(entry->path().extension().c_str(), L".lnk") != 0) {
        continue;
      }
      Microsoft::WRL::ComPtr<IShellLinkW> link;
      Microsoft::WRL::ComPtr<IPersistFile> file;
      wchar_t target[MAX_PATH];
      if (FAILED(::CoCreateInstance(CLSID_ShellLink, nullptr,
                                    CLSCTX_INPROC_SERVER,
                                    IID_PPV_ARGS(&link))) ||
          FAILED(link.As(&file)) ||
          FAILED(file->Load(path.c_str(), STGM_READWRITE)) ||
          FAILED(link->GetPath(target, MAX_PATH, nullptr, SLGP_RAWPATH)) ||
          _wcsicmp(target, exe) != 0) {
        continue;
      }
      // Only a picture of Lumit's own is replaced. One the user chose for the
      // shortcut is theirs to keep.
      wchar_t current[MAX_PATH];
      int index = 0;
      if (SUCCEEDED(link->GetIconLocation(current, MAX_PATH, &index)) &&
          (current[0] == L'\0' || _wcsnicmp(current, exe, home) == 0) &&
          _wcsicmp(current, icon.c_str()) != 0) {
        link->SetIconLocation(icon.c_str(), 0);
        file->Save(nullptr, TRUE);
      }
      ::SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, path.c_str(), nullptr);
    }
    ::CoTaskMemFree(folder);
  }
}

// The start-up splash's window. Any painted pixel drags it, and a see-through
// one lets the click through to whatever is underneath.
LRESULT CALLBACK SplashProc(HWND hwnd, UINT message, WPARAM wparam,
                            LPARAM lparam) {
  if (message == WM_NCHITTEST) {
    return HTCAPTION;
  }
  return ::DefWindowProcW(hwnd, message, wparam, lparam);
}

// The primary monitor, which the splash is centred on.
HMONITOR PrimaryMonitor() {
  return ::MonitorFromPoint(POINT{0, 0}, MONITOR_DEFAULTTOPRIMARY);
}

// A whole number out of a map Dart sent, which arrives as 32 or 64 bits.
int64_t IntArgument(const flutter::EncodableMap& args, const char* key) {
  auto found = args.find(flutter::EncodableValue(key));
  if (found == args.end()) {
    return 0;
  }
  if (const auto* value = std::get_if<int32_t>(&found->second)) {
    return *value;
  }
  if (const auto* value = std::get_if<int64_t>(&found->second)) {
    return *value;
  }
  return 0;
}

}  // namespace

bool ForwardToOpenLumit() {
  const std::vector<std::string> arguments = GetCommandLineArguments();
  // An extension package, a style, a preset, a theme or a graphics template
  // goes to any Lumit that is open. Anything else only to one kept running
  // in the background, a link among them however it ends.
  const bool package = std::any_of(
      arguments.begin(), arguments.end(), [](const std::string& argument) {
        if (_strnicmp(argument.c_str(), "lumit:", 6) == 0) {
          return false;
        }
        auto ends = [&argument](const char* ending) {
          const size_t size = std::strlen(ending);
          return argument.size() > size &&
                 _stricmp(argument.c_str() + argument.size() - size, ending) ==
                     0;
        };
        return ends(".lfx") || ends(".lumstyle") || ends(".lumfx") ||
               ends(".lumtheme") || ends(".lumt");
      });
  // A window carrying the mark, in a process started from this same file.
  // Another copy of Lumit elsewhere, a nightly beside a release for instance,
  // is left alone.
  struct Search {
    std::wstring exe;
    const wchar_t* mark;
    HWND found;
  } search{ProcessPath(::GetCurrentProcess()),
           package ? kOpenProp : kKeepRunningProp, nullptr};
  ::EnumWindows(
      [](HWND hwnd, LPARAM lparam) -> BOOL {
        auto* search = reinterpret_cast<Search*>(lparam);
        if (!::GetPropW(hwnd, search->mark)) {
          return TRUE;
        }
        DWORD pid = 0;
        ::GetWindowThreadProcessId(hwnd, &pid);
        HANDLE process =
            ::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
        if (!process) {
          return TRUE;
        }
        const std::wstring path = ProcessPath(process);
        ::CloseHandle(process);
        if (_wcsicmp(path.c_str(), search->exe.c_str()) != 0) {
          return TRUE;
        }
        search->found = hwnd;
        return FALSE;
      },
      reinterpret_cast<LPARAM>(&search));
  if (!search.found) {
    return false;
  }
  // The arguments one after another, each ended by a nought.
  std::string asked;
  for (const std::string& argument : arguments) {
    asked += argument;
    asked += '\0';
  }
  COPYDATASTRUCT copy{kOpenAskedCopy, static_cast<DWORD>(asked.size()),
                      asked.data()};
  // Windows only lets the program just used put a window in front, which is
  // this one, so it hands that on.
  DWORD pid = 0;
  ::GetWindowThreadProcessId(search.found, &pid);
  ::AllowSetForegroundWindow(pid);
  DWORD_PTR took = 0;
  return ::SendMessageTimeoutW(search.found, WM_COPYDATA, 0,
                               reinterpret_cast<LPARAM>(&copy),
                               SMTO_ABORTIFHUNG, 5000, &took) != 0 &&
         took != 0;
}

FlutterWindow::FlutterWindow(const flutter::DartProject& project)
    : project_(project) {}

FlutterWindow::~FlutterWindow() {}

bool FlutterWindow::OnCreate() {
  if (!Win32Window::OnCreate()) {
    return false;
  }
  ::SetPropW(GetHandle(), kOpenProp, reinterpret_cast<HANDLE>(1));

  RECT frame = GetClientArea();

  // The size here must match the window dimensions to avoid unnecessary surface
  // creation / destruction in the startup path.
  flutter_controller_ = std::make_unique<flutter::FlutterViewController>(
      frame.right - frame.left, frame.bottom - frame.top, project_);
  if (!flutter_controller_->engine() || !flutter_controller_->view()) {
    flutter_controller_ = nullptr;
    ::RemovePropW(GetHandle(), kOpenProp);
    return false;
  }
  RegisterPlugins(flutter_controller_->engine());

  // The zero-copy Viewer texture bridge: registers Vulkan viewer images with Flutter over the 'lumit/viewer_texture' channel. Built
  // here, once the engine exists; a null registrar leaves the Viewer on the
  // read-back path (the Dart side falls back automatically).
  if (auto* registrar = flutter_controller_->engine()->GetRegistrarForPlugin(
          "LumitViewerTexture")) {
    viewer_texture_bridge_ = std::make_unique<ViewerTextureBridge>(registrar);
  }

  // A nightly may wear the regular icon (lib/state/app_icon.dart): a path
  // puts that .ico on the window, the taskbar and the Start menu, and none
  // puts the executable's own back. The window's lasts as long as Lumit runs.
  // The shortcuts keep theirs.
  flutter::MethodChannel<> app_icon(
      flutter_controller_->engine()->messenger(), "lumit/app_icon",
      &flutter::StandardMethodCodec::GetInstance());
  app_icon.SetMethodCallHandler(
      [this](const flutter::MethodCall<>& call,
             std::unique_ptr<flutter::MethodResult<>> result) {
        HICON icon = nullptr;
        std::wstring shortcut_icon;
        if (const auto* path = std::get_if<std::string>(call.arguments())) {
          // The length asked for with -1 counts the terminator, which the
          // string then holds as a spare character; c_str() stops before it.
          const int length = ::MultiByteToWideChar(CP_UTF8, 0, path->c_str(),
                                                   -1, nullptr, 0);
          std::wstring wide(static_cast<size_t>(length > 0 ? length : 0),
                            L'\0');
          ::MultiByteToWideChar(CP_UTF8, 0, path->c_str(), -1, wide.data(),
                                length);
          icon = static_cast<HICON>(
              ::LoadImageW(nullptr, wide.c_str(), IMAGE_ICON, 0, 0,
                           LR_LOADFROMFILE | LR_DEFAULTSIZE));
          if (icon) {
            shortcut_icon = wide.c_str();
          }
        }
        // On a thread of its own: reading every shortcut in the Start menu
        // takes about a seventh of a second, and this one draws the window.
        std::thread([shortcut_icon] {
          if (SUCCEEDED(::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED))) {
            RefreshShortcutIcons(shortcut_icon);
            ::CoUninitialize();
          }
        }).detach();
        // No path, or a file that would not load: the icon it was built with.
        if (!icon) {
          icon = ::LoadIcon(::GetModuleHandle(nullptr),
                            MAKEINTRESOURCE(IDI_APP_ICON));
        }
        ::SendMessage(GetHandle(), WM_SETICON, ICON_BIG,
                      reinterpret_cast<LPARAM>(icon));
        ::SendMessage(GetHandle(), WM_SETICON, ICON_SMALL,
                      reinterpret_cast<LPARAM>(icon));
        // The tray wears the window's icon.
        if (tray_shown_) {
          ShowTray(true);
        }
        result->Success();
      });

  // The window has no title bar (win32_window.cpp), so Flutter draws the
  // buttons one would hold and says here what was pressed
  // (lib/shell/window_frame.dart). Every call answers whether the window is
  // maximised, which is all the button's drawing needs to know.
  flutter::MethodChannel<> window(
      flutter_controller_->engine()->messenger(), "lumit/window",
      &flutter::StandardMethodCodec::GetInstance());
  window.SetMethodCallHandler(
      [this](const flutter::MethodCall<>& call,
             std::unique_ptr<flutter::MethodResult<>> result) {
        const std::string& method = call.method_name();
        const auto* args = std::get_if<flutter::EncodableMap>(call.arguments());
        // A floating window, named by its handle (lib/shell/pop_out.dart),
        // or the main window when the call names none.
        HWND floating_window = nullptr;
        if (args) {
          const HWND named =
              reinterpret_cast<HWND>(IntArgument(*args, "window"));
          if (floating::IsFloating(named)) {
            floating_window = named;
          } else if (args->find(flutter::EncodableValue("window")) !=
                     args->end()) {
            // A window that has gone already: nothing to do to it.
            result->Success(flutter::EncodableValue(false));
            return;
          }
        }
        const HWND hwnd = floating_window ? floating_window : GetHandle();
        if (method == "mainHandle") {
          result->Success(flutter::EncodableValue(reinterpret_cast<int64_t>(GetHandle())));
          return;
        }
        if (method == "adopt") {
          if (floating_window) {
            floating::Adopt(
                floating_window, GetHandle(), BoolArgument(*args, "title"),
                BoolArgument(*args, "onTop"), BoolArgument(*args, "quiet"),
                static_cast<int>(IntArgument(*args, "minWidth")),
                static_cast<int>(IntArgument(*args, "minHeight")),
                [this](const char* told, HWND window) {
                  TellWindow(told, window);
                });
          }
          result->Success();
          return;
        }
        if (method == "frame") {
          result->Success(flutter::EncodableValue(floating::Frame(hwnd)));
          return;
        }
        if (method == "setFrame") {
          RECT bounds;
          if (floating_window && RectArgument(*args, "bounds", &bounds)) {
            floating::SetFrame(floating_window, bounds,
                               BoolArgument(*args, "maximised"));
          }
          result->Success();
          return;
        }
        if (method == "onTop") {
          if (floating_window) {
            floating::SetOnTop(floating_window, BoolArgument(*args, "on"));
          }
          result->Success();
          return;
        }
        if (method == "monitor") {
          RECT display;
          if (floating_window && RectArgument(*args, "display", &display)) {
            floating::Monitor(floating_window, display);
          }
          result->Success();
          return;
        }
        if (method == "displays") {
          result->Success(flutter::EncodableValue(floating::Displays()));
          return;
        }
        if (method == "keyboardLayout") {
          result->Success(flutter::EncodableValue(
              reinterpret_cast<int64_t>(::GetKeyboardLayout(0))));
          return;
        }
        if (method == "ghost") {
          RECT rect;
          if (args && RectArgument(*args, "rect", &rect)) {
            floating::ShowGhost(
                rect, static_cast<uint32_t>(IntArgument(*args, "colour")));
          } else {
            floating::HideGhost();
          }
          result->Success();
          return;
        }
        // The start-up splash (lib/shell/splash_window.dart). Nothing to
        // show when Lumit was started into the tray.
        if (method == "splashScale") {
          if (start_hidden_) {
            result->Success();
          } else {
            result->Success(flutter::EncodableValue(
                FlutterDesktopGetDpiForMonitor(PrimaryMonitor()) / 96.0));
          }
          return;
        }
        if (method == "splash") {
          const std::vector<uint8_t>* bytes = nullptr;
          if (args) {
            auto found = args->find(flutter::EncodableValue("bytes"));
            if (found != args->end()) {
              bytes = std::get_if<std::vector<uint8_t>>(&found->second);
            }
          }
          const bool shown =
              !start_hidden_ && args && bytes &&
              ShowSplash(static_cast<int>(IntArgument(*args, "width")),
                         static_cast<int>(IntArgument(*args, "height")),
                         *bytes);
          result->Success(flutter::EncodableValue(shown));
          return;
        }
        if (method == "splashClose") {
          const bool was_up = splash_ != nullptr;
          CloseSplash();
          if (!start_hidden_ && !::IsWindowVisible(hwnd)) {
            Show();
            // Its first frame was drawn while it was hidden.
            flutter_controller_->ForceRedraw();
          }
          if (was_up) {
            ::SetForegroundWindow(hwnd);
          }
          result->Success();
          return;
        }
        if (method == "drag") {
          // What a press on a title bar does. Flutter holds the mouse while a
          // button is down, and Windows will not move a window until it lets
          // go. Posted, so this call has answered before the move begins.
          ::ReleaseCapture();
          ::PostMessage(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0);
        } else if (method == "minimise") {
          ::ShowWindow(hwnd, SW_MINIMIZE);
        } else if (method == "maximise") {
          ::ShowWindow(hwnd, ::IsZoomed(hwnd) ? SW_RESTORE : SW_MAXIMIZE);
        } else if (method == "maximiseButton") {
          // Where the button is, sent each time it moves.
          if (args) {
            const RECT button = {
                static_cast<LONG>(IntArgument(*args, "left")),
                static_cast<LONG>(IntArgument(*args, "top")),
                static_cast<LONG>(IntArgument(*args, "right")),
                static_cast<LONG>(IntArgument(*args, "bottom"))};
            if (floating_window) {
              floating::SetMaximiseButton(floating_window, button);
            } else {
              maximise_button_ = button;
            }
          }
        } else if (method == "close") {
          ::PostMessage(hwnd, WM_CLOSE, 0, 0);
        } else if (method == "background") {
          // Settings: whether closing the window keeps Lumit running in the
          // tray (lib/state/background.dart), and the tray menu's words.
          auto text = [args](const char* key) -> std::wstring {
            if (args) {
              auto found = args->find(flutter::EncodableValue(key));
              if (found != args->end()) {
                if (const auto* value = std::get_if<std::string>(&found->second)) {
                  return Utf16FromUtf8(*value);
                }
              }
            }
            return L"";
          };
          auto flag = [args](const char* key) {
            if (!args) {
              return false;
            }
            auto found = args->find(flutter::EncodableValue(key));
            const bool* value = found == args->end()
                                    ? nullptr
                                    : std::get_if<bool>(&found->second);
            return value && *value;
          };
          listening_for_quit_ = true;
          keep_running_ = flag("keep");
          tray_open_ = text("open");
          tray_quit_ = text("quit");
          if (keep_running_) {
            ::SetPropW(hwnd, kKeepRunningProp, reinterpret_cast<HANDLE>(1));
          } else {
            ::RemovePropW(hwnd, kKeepRunningProp);
          }
          ShowTray(keep_running_);
          SetOpenAtSignIn(keep_running_ && flag("signIn"));
          // Started at sign-in with nothing now to come back from: the window
          // is the only way back, so it shows.
          if (!keep_running_ && start_hidden_) {
            Reveal();
          }
        } else if (method == "show") {
          Reveal();
        } else if (method == "notify") {
          // An export ended while Lumit wasn't in front (notify.cpp).
          auto text = [args](const char* key) -> std::wstring {
            if (args) {
              auto found = args->find(flutter::EncodableValue(key));
              if (found != args->end()) {
                if (const auto* value = std::get_if<std::string>(&found->second)) {
                  return Utf16FromUtf8(*value);
                }
              }
            }
            return L"";
          };
          ShowNotification(hwnd, text("title"), text("body"));
        } else if (method == "ground" && args) {
          const auto colour =
              static_cast<uint32_t>(IntArgument(*args, "colour"));
          ground_ = RGB((colour >> 16) & 0xff, (colour >> 8) & 0xff,
                        colour & 0xff);
        } else if (method == "backdrop") {
          // The style's see-through window (backdrop.cpp).
          std::string kind;
          bool dark = true;
          if (args) {
            auto found = args->find(flutter::EncodableValue("kind"));
            if (found != args->end()) {
              if (const auto* value = std::get_if<std::string>(&found->second)) {
                kind = *value;
              }
            }
            found = args->find(flutter::EncodableValue("dark"));
            if (found != args->end()) {
              if (const auto* value = std::get_if<bool>(&found->second)) {
                dark = *value;
              }
            }
          }
          backdrop_ = kind;
          backdrop_dark_ = dark;
          const bool showing =
              SetBackdrop(hwnd, solid_only_ ? "" : kind, dark);
          // The window's own surface is cleared under Flutter (WM_ERASEBKGND).
          ::InvalidateRect(hwnd, nullptr, TRUE);
          result->Success(flutter::EncodableValue(showing));
          return;
        }
        result->Success(flutter::EncodableValue(::IsZoomed(hwnd) != 0));
      });

  // What a second start passed on (WM_COPYDATA below), until Dart takes it,
  // as macOS's runner does with what the Finder asks for.
  flutter::MethodChannel<> open(flutter_controller_->engine()->messenger(),
                                "lumit/open",
                                &flutter::StandardMethodCodec::GetInstance());
  open.SetMethodCallHandler(
      [this](const flutter::MethodCall<>& call,
             std::unique_ptr<flutter::MethodResult<>> result) {
        if (call.method_name() != "take") {
          result->NotImplemented();
          return;
        }
        flutter::EncodableList asked;
        for (const std::string& argument : open_waiting_) {
          asked.emplace_back(argument);
        }
        open_waiting_.clear();
        result->Success(flutter::EncodableValue(asked));
      });

  SetChildContent(flutter_controller_->view()->GetNativeWindow());

  flutter_controller_->engine()->SetNextFrameCallback([&]() {
    // With the splash up, the window shows when the splash goes.
    if (!start_hidden_ && !splash_) {
      this->Show();
    }
  });

  // Flutter can complete the first frame before the "show window" callback is
  // registered. The following call ensures a frame is pending to ensure the
  // window is shown. It is a no-op if the first frame hasn't completed yet.
  flutter_controller_->ForceRedraw();

  ::SetTimer(GetHandle(), kShowAnywayTimer, kShowAnywayAfterMs, nullptr);

  return true;
}

void FlutterWindow::OnDestroy() {
  // Tear the texture bridge down first: it holds a registrar wrapper over the
  // engine, so it must go before the controller (and its engine) do.
  viewer_texture_bridge_ = nullptr;
  ShowTray(false);
  CloseSplash();

  if (flutter_controller_) {
    flutter_controller_ = nullptr;
  }

  Win32Window::OnDestroy();
}

LRESULT
FlutterWindow::MessageHandler(HWND hwnd, UINT const message,
                              WPARAM const wparam,
                              LPARAM const lparam) noexcept {
  // Kept running in the background, closing the window only hides it. Asked
  // before Flutter, which would otherwise take the close for a quit. Quit in
  // the tray goes through Dart instead, and never comes here.
  if (message == WM_CLOSE && keep_running_) {
    ::ShowWindow(hwnd, SW_HIDE);
    floating::HideAll();
    Tell("lumit/window", "hidden");
    return 0;
  }

  // Flutter asks Dart before quitting only when this is the last window of
  // the process, and the text services and ANGLE keep hidden ones of their
  // own. Dart sends "background" just after it starts listening for "quit".
  // Until then there is no work to save. The floating windows stay as they
  // are, so the next start opens them where they were.
  if (message == WM_CLOSE) {
    if (listening_for_quit_) {
      Tell("lumit/window", "quit");
    } else {
      ::PostQuitMessage(0);
    }
    return 0;
  }

  // Give Flutter, including plugins, an opportunity to handle window messages.
  if (flutter_controller_) {
    std::optional<LRESULT> result =
        flutter_controller_->HandleTopLevelWindowProc(hwnd, message, wparam,
                                                      lparam);
    if (result) {
      return *result;
    }
  }

  switch (message) {
    case WM_TIMER:
      if (wparam == kReopenTimer) {
        Reopen(L"");
        return 0;
      }
      if (wparam == kDisplaysTimer) {
        ::KillTimer(hwnd, kDisplaysTimer);
        Tell("lumit/window", "displaysChanged");
        return 0;
      }
      if (wparam == kShowAnywayTimer) {
        ::KillTimer(hwnd, kShowAnywayTimer);
        // Already up is the ordinary case: the first frame arrived and showed
        // it. Only a window nobody has seen is shown from here, so one the
        // user has since minimised is left where they put it.
        // A splash still up means start-up is still going, and saying so.
        if (!::IsWindowVisible(hwnd) && !start_hidden_ && !splash_) {
          this->Show();
        }
        return 0;
      }
      break;
    case WM_FONTCHANGE:
      if (flutter_controller_) {
        flutter_controller_->engine()->ReloadSystemFonts();
      }
      break;
    // A display came, went or changed: the floating windows' places are
    // looked at again (lib/shell/dock_widget.dart).
    case WM_DISPLAYCHANGE:
      ::SetTimer(hwnd, kDisplaysTimer, kDisplaysAfterMs, nullptr);
      break;
    case WM_INPUTLANGCHANGE:
      Tell("lumit/window", "keyboardLayoutChanged");
      break;
    // Over the maximise button the frame answers the hit test
    // (win32_window.cpp), so the mouse comes here and not to Flutter. Flutter
    // still draws the button and is told when to light it. The press is kept
    // from Windows, which would draw a button of its own.
    case WM_NCMOUSEMOVE:
      if ((wparam == HTMAXBUTTON) != maximise_hover_) {
        maximise_hover_ = !maximise_hover_;
        maximise_pressed_ = false;
        if (maximise_hover_) {
          TRACKMOUSEEVENT track = {sizeof(track), TME_LEAVE | TME_NONCLIENT,
                                   hwnd};
          ::TrackMouseEvent(&track);
        }
        Tell("lumit/window",
             maximise_hover_ ? "maximiseHover" : "maximiseLeave");
      }
      break;
    case WM_NCMOUSELEAVE:
      if (maximise_hover_) {
        maximise_hover_ = maximise_pressed_ = false;
        Tell("lumit/window", "maximiseLeave");
      }
      break;
    case WM_NCLBUTTONDOWN:
    case WM_NCLBUTTONDBLCLK:
      if (wparam == HTMAXBUTTON) {
        maximise_pressed_ = true;
        return 0;
      }
      break;
    case WM_NCLBUTTONUP:
      if (wparam == HTMAXBUTTON) {
        if (maximise_pressed_) {
          maximise_pressed_ = false;
          ::ShowWindow(hwnd, ::IsZoomed(hwnd) ? SW_RESTORE : SW_MAXIMIZE);
        }
        return 0;
      }
      break;
    // The window's own surface shows wherever Flutter's room is clear, so
    // under a see-through window it is painted clear: black, over a stretched
    // frame. Under a solid one it is the theme's own ground, which shows until
    // Flutter's first picture is on screen and where a resize runs ahead of it.
    case WM_ERASEBKGND: {
      const bool clear = backdrop_ == "tint" || backdrop_ == "blur";
      RECT client;
      ::GetClientRect(hwnd, &client);
      const HBRUSH brush = ::CreateSolidBrush(clear ? RGB(0, 0, 0) : ground_);
      ::FillRect(reinterpret_cast<HDC>(wparam), &client, brush);
      ::DeleteObject(brush);
      return 1;
    }
    // Transparency effects switched in Windows' settings, or the colours
    // changed, which puts the frame's own dark or light back. Flutter asks
    // for the backdrop again and learns whether it is showing.
    case WM_SETTINGCHANGE:
    case WM_DWMCOLORIZATIONCOLORCHANGED:
      if (backdrop_ == "tint" || backdrop_ == "blur") {
        Win32Window::MessageHandler(hwnd, message, wparam, lparam);
        SetBackdrop(hwnd, solid_only_ ? "" : backdrop_, backdrop_dark_);
        Tell("lumit/window", "backdrop");
        return 0;
      }
      break;
    case kTrayMessage:
      if (lparam == WM_LBUTTONUP) {
        Reveal();
      } else if (lparam == WM_RBUTTONUP) {
        TrayMenu();
      }
      return 0;
    case kNotifyClickMessage:
      Reveal();
      return 0;
    case WM_COPYDATA: {
      // A second start's arguments (ForwardToOpenLumit).
      const auto* copy = reinterpret_cast<const COPYDATASTRUCT*>(lparam);
      if (copy->dwData != kOpenAskedCopy) {
        break;
      }
      const std::string all(static_cast<const char*>(copy->lpData),
                            copy->cbData);
      bool background = false;
      const size_t before = open_waiting_.size();
      for (size_t at = 0; at < all.size();) {
        size_t end = all.find('\0', at);
        if (end == std::string::npos) {
          end = all.size();
        }
        const std::string argument = all.substr(at, end - at);
        if (argument == "--background") {
          background = true;
        } else if (!argument.empty()) {
          open_waiting_.push_back(argument);
        }
        at = end + 1;
      }
      // Another start at sign-in has nothing to show.
      if (!background) {
        Reveal();
      }
      if (open_waiting_.size() > before) {
        Tell("lumit/open", "open");
      }
      return TRUE;
    }
  }

  // What the Vulkan shell has to say about the card
  // (native/vulkan/windows_compositor.h).
  static const UINT graphics = ::RegisterWindowMessageW(L"LumitGraphics");
  if (message == graphics) {
    if (wparam == 3) {
      VulkanUnavailable();
      ::ExitProcess(EXIT_FAILURE);
    }
    if (wparam == 1) {
      GraphicsLost();
    } else {
      solid_only_ = true;
      Tell("lumit/window", "backdrop");
    }
    return 0;
  }

  // Explorer started again and the tray with it, empty.
  static const UINT taskbar_created =
      ::RegisterWindowMessageW(L"TaskbarCreated");
  if (message == taskbar_created && tray_shown_) {
    tray_shown_ = false;
    ShowTray(true);
  }

  return Win32Window::MessageHandler(hwnd, message, wparam, lparam);
}

void FlutterWindow::Reveal() {
  const HWND hwnd = GetHandle();
  if (start_hidden_) {
    // The first showing, which knows whether the window was left maximised.
    start_hidden_ = false;
    Show();
  } else if (::IsIconic(hwnd)) {
    ::ShowWindow(hwnd, SW_RESTORE);
  } else {
    ::ShowWindow(hwnd, SW_SHOW);
  }
  floating::ShowHidden();
  ::SetForegroundWindow(hwnd);
  if (flutter_controller_) {
    flutter_controller_->ForceRedraw();
  }
}

bool FlutterWindow::ShowSplash(int width, int height,
                               const std::vector<uint8_t>& rgba) {
  if (width <= 0 || height <= 0 ||
      rgba.size() < static_cast<size_t>(width) * height * 4) {
    return false;
  }
  const HINSTANCE instance = ::GetModuleHandle(nullptr);
  POINT* place = nullptr;
  POINT centre{};
  if (!splash_) {
    static const wchar_t kClass[] = L"LUMIT_SPLASH";
    WNDCLASSW splash_class{};
    splash_class.lpfnWndProc = SplashProc;
    splash_class.hInstance = instance;
    splash_class.lpszClassName = kClass;
    splash_class.hCursor = ::LoadCursor(nullptr, IDC_ARROW);
    splash_class.hIcon = ::LoadIcon(instance, MAKEINTRESOURCE(IDI_APP_ICON));
    // Fails harmlessly once the class is there.
    ::RegisterClassW(&splash_class);
    // Its own taskbar button, so there is something to see Lumit by while
    // the main window is still hidden.
    splash_ = ::CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, kClass,
                                L"Lumit", WS_POPUP, 0, 0, width, height,
                                nullptr, nullptr, instance, nullptr);
    if (!splash_) {
      return false;
    }
    // Centred on the primary monitor's work area the first time only, so a
    // splash somebody dragged stays where they put it.
    MONITORINFO monitor{sizeof(monitor)};
    ::GetMonitorInfoW(PrimaryMonitor(), &monitor);
    const RECT& work = monitor.rcWork;
    centre = POINT{work.left + (work.right - work.left - width) / 2,
                   work.top + (work.bottom - work.top - height) / 2};
    place = &centre;
  }

  // Dart sends premultiplied RGBA; a layered window wants premultiplied BGRA.
  BITMAPINFO info{};
  info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  info.bmiHeader.biWidth = width;
  info.bmiHeader.biHeight = -height;  // top row first
  info.bmiHeader.biPlanes = 1;
  info.bmiHeader.biBitCount = 32;
  info.bmiHeader.biCompression = BI_RGB;
  void* bits = nullptr;
  const HDC screen = ::GetDC(nullptr);
  const HDC memory = ::CreateCompatibleDC(screen);
  const HBITMAP bitmap =
      ::CreateDIBSection(screen, &info, DIB_RGB_COLORS, &bits, nullptr, 0);
  BOOL drawn = FALSE;
  if (bitmap && bits) {
    auto* out = static_cast<uint8_t*>(bits);
    const size_t count = static_cast<size_t>(width) * height * 4;
    for (size_t i = 0; i < count; i += 4) {
      out[i] = rgba[i + 2];
      out[i + 1] = rgba[i + 1];
      out[i + 2] = rgba[i];
      out[i + 3] = rgba[i + 3];
    }
    const HGDIOBJ old = ::SelectObject(memory, bitmap);
    SIZE size{width, height};
    POINT origin{0, 0};
    BLENDFUNCTION blend{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
    drawn = ::UpdateLayeredWindow(splash_, screen, place, &size, memory,
                                  &origin, 0, &blend, ULW_ALPHA);
    ::SelectObject(memory, old);
  }
  if (bitmap) {
    ::DeleteObject(bitmap);
  }
  ::DeleteDC(memory);
  ::ReleaseDC(nullptr, screen);
  if (drawn && !::IsWindowVisible(splash_)) {
    ::ShowWindow(splash_, SW_SHOW);
  }
  return drawn != FALSE;
}

void FlutterWindow::CloseSplash() {
  if (splash_) {
    ::DestroyWindow(splash_);
    splash_ = nullptr;
  }
}

void FlutterWindow::ShowTray(bool shown) {
  NOTIFYICONDATAW tray{};
  tray.cbSize = sizeof(tray);
  tray.hWnd = GetHandle();
  tray.uID = 1;
  if (!shown) {
    if (tray_shown_) {
      ::Shell_NotifyIconW(NIM_DELETE, &tray);
    }
    tray_shown_ = false;
    return;
  }
  tray.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
  tray.uCallbackMessage = kTrayMessage;
  tray.hIcon = reinterpret_cast<HICON>(
      ::SendMessage(GetHandle(), WM_GETICON, ICON_SMALL, 0));
  if (!tray.hIcon) {
    tray.hIcon = static_cast<HICON>(::LoadImageW(
        ::GetModuleHandle(nullptr), MAKEINTRESOURCE(IDI_APP_ICON), IMAGE_ICON,
        ::GetSystemMetrics(SM_CXSMICON), ::GetSystemMetrics(SM_CYSMICON), 0));
  }
  wcscpy_s(tray.szTip, L"Lumit");
  if (::Shell_NotifyIconW(tray_shown_ ? NIM_MODIFY : NIM_ADD, &tray)) {
    tray_shown_ = true;
  }
}

void FlutterWindow::TrayMenu() {
  const HWND hwnd = GetHandle();
  HMENU menu = ::CreatePopupMenu();
  ::AppendMenuW(menu, MF_STRING, 1, tray_open_.c_str());
  ::AppendMenuW(menu, MF_STRING, 2, tray_quit_.c_str());
  POINT at;
  ::GetCursorPos(&at);
  // Without this the menu stays up after a click somewhere else.
  ::SetForegroundWindow(hwnd);
  const UINT chosen = ::TrackPopupMenu(
      menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0,
      hwnd, nullptr);
  ::DestroyMenu(menu);
  if (chosen == 1) {
    Reveal();
  } else if (chosen == 2) {
    Tell("lumit/window", "quit");
  }
}

void FlutterWindow::VulkanUnavailable() {
  ::MessageBoxW(nullptr,
                L"Lumit could not start Vulkan. Make sure Vulkan is "
                L"installed.",
                L"Lumit", MB_OK | MB_ICONERROR);
}

void FlutterWindow::GraphicsLost() {
  // The next start must not take this Lumit for one that opens things.
  ::RemovePropW(GetHandle(), kKeepRunningProp);
  ::RemovePropW(GetHandle(), kOpenProp);
  ::MessageBoxW(nullptr, L"The graphics driver was reset. Lumit will reopen.",
                L"Lumit", MB_OK | MB_ICONWARNING | MB_SETFOREGROUND);
  ::SetTimer(GetHandle(), kReopenTimer, kReopenAfterMs, nullptr);
  flutter::MethodChannel<>(flutter_controller_->engine()->messenger(),
                           "lumit/window",
                           &flutter::StandardMethodCodec::GetInstance())
      .InvokeMethod(
          "reopen", nullptr,
          std::make_unique<flutter::MethodResultFunctions<>>(
              [this](const flutter::EncodableValue* project) {
                const auto* path =
                    project ? std::get_if<std::string>(project) : nullptr;
                Reopen(path ? Utf16FromUtf8(*path) : L"");
              },
              [this](const std::string&, const std::string&,
                     const flutter::EncodableValue*) { Reopen(L""); },
              [this] { Reopen(L""); }));
}

void FlutterWindow::Reopen(const std::wstring& project) {
  std::wstring line = L"\"" + ExePath() + L"\"";
  if (!project.empty()) {
    line += L" \"" + project + L"\"";
  }
  STARTUPINFOW startup{sizeof(startup)};
  PROCESS_INFORMATION started{};
  if (::CreateProcessW(nullptr, line.data(), nullptr, nullptr, FALSE, 0,
                       nullptr, nullptr, &startup, &started)) {
    ::CloseHandle(started.hThread);
    ::CloseHandle(started.hProcess);
  }
  // Not an ordinary exit: that waits for a card that no longer answers.
  ::TerminateProcess(::GetCurrentProcess(), EXIT_FAILURE);
}

void FlutterWindow::Tell(const char* channel, const char* method) {
  if (!flutter_controller_) {
    return;
  }
  flutter::MethodChannel<>(flutter_controller_->engine()->messenger(), channel,
                           &flutter::StandardMethodCodec::GetInstance())
      .InvokeMethod(method, nullptr);
}

void FlutterWindow::TellWindow(const char* method, HWND window) {
  if (!flutter_controller_) {
    return;
  }
  flutter::MethodChannel<>(flutter_controller_->engine()->messenger(),
                           "lumit/window",
                           &flutter::StandardMethodCodec::GetInstance())
      .InvokeMethod(method,
                    std::make_unique<flutter::EncodableValue>(
                        flutter::EncodableMap{
                            {flutter::EncodableValue("window"),
                             flutter::EncodableValue(
                                 reinterpret_cast<int64_t>(window))},
                        }));
}
