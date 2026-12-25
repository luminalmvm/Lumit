#ifndef RUNNER_WIN32_WINDOW_H_
#define RUNNER_WIN32_WINDOW_H_

#include <windows.h>

#include <functional>
#include <memory>
#include <string>

class Win32Window {
 public:
  struct Point {
    unsigned int x;
    unsigned int y;
    Point(unsigned int x, unsigned int y) : x(x), y(y) {}
  };

  struct Size {
    unsigned int width;
    unsigned int height;
    Size(unsigned int width, unsigned int height)
        : width(width), height(height) {}
  };

  Win32Window();
  virtual ~Win32Window();

  // Creates a win32 window with |title|, maximised on the default monitor.
  // |origin| and |size| are the position and size it un-maximises to on a first
  // run; they are specified to the OS in physical pixels, hence to ensure a
  // consistent size this function will scale the inputted width and height as
  // as appropriate for the default monitor. A run that has a remembered
  // geometry (see win32_window.cpp) uses that instead, on whichever monitor it
  // was left on. The window is invisible until |Show| is called. Returns true
  // if the window was created successfully.
  bool Create(const std::wstring& title, const Point& origin, const Size& size);

  bool Show();

  void Destroy();

  void SetChildContent(HWND content);

  // Returns nullptr if the window has been destroyed.
  HWND GetHandle();

  // If true, closing this window will quit the application.
  void SetQuitOnClose(bool quit_on_close);

  RECT GetClientArea();

 protected:
  virtual LRESULT MessageHandler(HWND window,
                                 UINT const message,
                                 WPARAM const wparam,
                                 LPARAM const lparam) noexcept;

  // Subclasses should return false if setup fails.
  virtual bool OnCreate();

  virtual void OnDestroy();

  // Where Flutter drew the maximise button, in the client area's physical
  // pixels (lib/shell/window_frame.dart). The hit test names it, which is how
  // Windows 11 knows to open its snap layouts there.
  RECT maximise_button_ = {};

 private:
  friend class WindowClassRegistrar;

  static LRESULT CALLBACK WndProc(HWND const window,
                                  UINT const message,
                                  WPARAM const wparam,
                                  LPARAM const lparam) noexcept;

  static Win32Window* GetThisFromHandle(HWND const window) noexcept;

  static void UpdateTheme(HWND const window);

  bool quit_on_close_ = false;

  // Whether this window is to be shown maximised — the default, and what the
  // last run left behind on every run after the first. Set in |Create|, which
  // has already given the window the matching geometry; |Show| only needs to
  // agree with it.
  bool restore_maximized_ = true;

  HWND window_handle_ = nullptr;

  HWND child_content_ = nullptr;
};

#endif  // RUNNER_WIN32_WINDOW_H_
