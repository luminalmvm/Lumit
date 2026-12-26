#pragma once
#include <WebView2.h>
#include <wil/com.h>

#include <string>
#include <vector>

// The request filter belongs to the controller and outlives every callback.
class Webview {
 public:
  explicit Webview(ICoreWebView2* page) : webview_(page) {}
  ~Webview() {
    if (webview_) webview_->remove_WebResourceRequested(request_token_);
  }
  bool IsValid() const { return bool(webview_); }
  bool LimitRequests(const std::string&, const std::string&,
                     const std::vector<std::string>&, const std::string&);

 private:
  void OnRequest(ICoreWebView2WebResourceRequestedEventArgs*);
  void ServeFile(const std::wstring&, ICoreWebView2WebResourceRequest*,
                 ICoreWebView2WebResourceRequestedEventArgs*);
  void Answer(ICoreWebView2WebResourceRequestedEventArgs*, int, IStream*,
              const std::wstring&);
  wil::com_ptr<ICoreWebView2> webview_;
  wil::com_ptr<ICoreWebView2Environment> environment_;
  EventRegistrationToken request_token_{};
  std::wstring own_host_, folder_, policy_;
  std::vector<std::wstring> hosts_;
};
