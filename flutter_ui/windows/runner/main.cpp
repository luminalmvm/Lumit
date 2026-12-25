#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>

#include <algorithm>
#include <string>

#include "flutter_window.h"
#include "utils.h"

// A laptop with two graphics cards starts a process on the integrated one
// unless the executable says otherwise. The Nvidia and AMD drivers look for
// these two exported values, which is the same switch as setting Lumit to
// High performance in Windows graphics settings by hand. Flutter itself is
// told the same below, since not every driver reads these.
extern "C" {
__declspec(dllexport) DWORD NvOptimusEnablement = 0x00000001;
__declspec(dllexport) int AmdPowerXpressRequestHighPerformance = 0x00000001;
}

// Flutter, the plugins, the bridge and FFmpeg all live in lib\ beside the exe.
// This puts that folder on the search path, straight after the exe's own. It
// has to run before anything touches Flutter, which is why those libraries
// are delay-loaded (windows/CMakeLists.txt).
//
// A delay-loaded library that can't be found ends the process without a word,
// so Flutter is loaded here first. If lib\ has gone, Windows gets to say so
// in its own words and the user's language.
static void AddLibFolderToSearchPath() {
  // 32,768 characters is the longest path Windows has.
  std::wstring path(32768, L'\0');
  path.resize(::GetModuleFileNameW(nullptr, path.data(),
                                   static_cast<DWORD>(path.size())));
  path.resize(path.find_last_of(L'\\') + 1);
  path += L"lib";
  ::SetDllDirectoryW(path.c_str());

  const std::wstring flutter = path + L"\\flutter_windows.dll";
  if (::LoadLibraryW(flutter.c_str()) == nullptr) {
    wchar_t *why = nullptr;
    ::FormatMessageW(FORMAT_MESSAGE_ALLOCATE_BUFFER |
                         FORMAT_MESSAGE_FROM_SYSTEM |
                         FORMAT_MESSAGE_IGNORE_INSERTS,
                     nullptr, ::GetLastError(), 0,
                     reinterpret_cast<wchar_t *>(&why), 0, nullptr);
    const std::wstring message =
        flutter + L"\n\n" + (why != nullptr ? why : L"");
    ::MessageBoxW(nullptr, message.c_str(), L"Lumit", MB_OK | MB_ICONERROR);
    ::ExitProcess(EXIT_FAILURE);
  }
}

// The installer holds this mutex while it replaces Lumit's files
// (packaging/windows/lumit.iss). Starting then would hold some of them open
// and leave half an update, so this start gives way. The installer opens
// Lumit itself when it's done, with --after-update to get past this.
static bool UpdateInProgress(const wchar_t *command_line) {
  if (::wcsstr(command_line, L"--after-update") != nullptr) {
    return false;
  }
  HANDLE setup = ::OpenMutexW(SYNCHRONIZE, FALSE, L"LumitSetup");
  if (setup == nullptr) {
    return false;
  }
  ::CloseHandle(setup);
  return true;
}

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  if (UpdateInProgress(command_line)) {
    return EXIT_SUCCESS;
  }
  AddLibFolderToSearchPath();

  // Kept running in the background, Lumit is one Lumit: opening it again
  // shows that one, with whatever this start was asked to open. A package
  // always goes to the Lumit already open.
  if (ForwardToOpenLumit()) {
    return EXIT_SUCCESS;
  }

  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  flutter::DartProject project(L"data");

  // Lumit ships on Skia, pinned here so the shipped binary does not depend on
  // how it was launched. Impeller on Windows is GLES over ANGLE with no
  // partial repaint: it costs ~25 ms of raster thread per maximised frame
  // against Skia's ~5 ms and measures 20-36 fps where Skia measures 99-146,
  // so it cannot meet the 60 fps mandate
  // (docs/impl/ui-performance.md 2.4/4.1/7.2). Flip this back to
  // ImpellerSwitch::Default the day a Flutter upgrade's re-run of the 2.4 A/B
  // shows Impeller clearing the mandate in the owner's conditions.
  project.set_impeller_switch(flutter::ImpellerSwitch::Disabled);

  // The engine draws the Viewer on the high performance card, and Flutter
  // has to show it on the same one. Left to itself Flutter takes Windows'
  // default card, which on a two-card machine whose driver ignores the exports
  // above is the integrated one, and the Viewer's picture then crosses cards
  // and comes out black or scrambled.
  project.set_gpu_preference(flutter::GpuPreference::HighPerformancePreference);

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();
  // Started at sign-in, to sit in the tray until it is opened.
  const bool background =
      std::find(command_line_arguments.begin(), command_line_arguments.end(),
                "--background") != command_line_arguments.end();

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  if (background) {
    window.StartHidden();
  }
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(1280, 720);
  if (!window.Create(L"Lumit", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }
  ::DestroyWindow(window.GetHandle());

  // Dart can approve an exit by posting WM_QUIT while the window still
  // exists. Release the viewer and Flutter while COM is available.
  if (window.GetHandle()) {
    ::DestroyWindow(window.GetHandle());
  }
  ::CoUninitialize();
  return EXIT_SUCCESS;
}
