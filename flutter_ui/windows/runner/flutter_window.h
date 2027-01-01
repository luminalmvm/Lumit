#ifndef RUNNER_FLUTTER_WINDOW_H_
#define RUNNER_FLUTTER_WINDOW_H_

#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include "viewer_texture_bridge.h"
#include "win32_window.h"

class FlutterWindow : public Win32Window {
 public:
  explicit FlutterWindow(const flutter::DartProject& project);
  virtual ~FlutterWindow();
  static void VulkanUnavailable();

  // Keep the window hidden until it is asked for: Lumit was started at
  // sign-in, to sit in the tray. Called before Create.
  void StartHidden() { start_hidden_ = true; }

 protected:
  // Win32Window:
  bool OnCreate() override;
  void OnDestroy() override;
  LRESULT MessageHandler(HWND window, UINT const message, WPARAM const wparam,
                         LPARAM const lparam) noexcept override;

 private:
  flutter::DartProject project_;

  std::unique_ptr<flutter::FlutterViewController> flutter_controller_;

  // The zero-copy Viewer texture bridge, created once the engine is up.
  std::unique_ptr<ViewerTextureBridge> viewer_texture_bridge_;

  // Show the window and bring it to the front, from the tray or a second
  // start.
  void Reveal();

  // Put Lumit's icon in the tray, or take it away.
  void ShowTray(bool shown);

  // Put the start-up splash on screen, or give it new pixels:
  // premultiplied RGBA, |width| by |height|. False if it could not.
  bool ShowSplash(int width, int height, const std::vector<uint8_t>& rgba);

  void CloseSplash();

  // The splash's window while it is up. The main window waits for it to go.
  HWND splash_ = nullptr;

  // The tray icon's menu, at the pointer.
  void TrayMenu();

  // The graphics driver was reset, and took Flutter's drawing with it. Say so
  // and start Lumit again on the open project.
  void GraphicsLost();

  // Start Lumit again with |project|, or with none, and end this one.
  void Reopen(const std::wstring& project);

  // Say |method| to Dart on |channel|, with no arguments.
  void Tell(const char* channel, const char* method);

  // Say |method| to Dart on lumit/window, about the floating window |window|.
  void TellWindow(const char* method, HWND window);

  // The pointer is on the maximise button, and was pressed there.
  bool maximise_hover_ = false;
  bool maximise_pressed_ = false;

  // Started at sign-in and not shown yet.
  bool start_hidden_ = false;

  // Settings says closing the window keeps Lumit running in the tray.
  bool keep_running_ = false;
  bool listening_for_quit_ = false;

  bool tray_shown_ = false;
  std::wstring tray_open_, tray_quit_;

  // What a second start passed on, until Dart takes it (lumit/open).
  std::vector<std::string> open_waiting_;

  // The backdrop Flutter last asked for, put back when Windows' settings
  // change.
  std::string backdrop_;
  bool backdrop_dark_ = true;

  COLORREF ground_ = RGB(8, 9, 11);

  // The graphics card has no way to show what is behind a window.
  bool solid_only_ = false;
};

// Hand this start's arguments to a Lumit from the same folder that is kept
// running in the background, or that is open at all when they name an
// extension package, and bring it forward. True when one took them, and this
// start has nothing more to do.
bool ForwardToOpenLumit();

#endif  // RUNNER_FLUTTER_WINDOW_H_
