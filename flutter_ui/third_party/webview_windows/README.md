# Windows extension panels

Lumit hosts WebView2 in a native child window and requests Vulkan for web graphics. The Flutter panel controls its placement, input and clipping through the private `lumit/extension_views` channel. The request filter serves local extension files and enforces the manifest's network policy.
