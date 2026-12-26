#pragma once
#include <flutter_linux/flutter_linux.h>

// Register this engine's Vulkan viewer mailbox with the Flutter messenger.
void viewer_texture_bridge_register(FlEngine* engine);

// Whether the engine has the card and a surface to draw the window on.
gboolean viewer_texture_bridge_ready(FlEngine* engine);

// Have the windows show what is behind them, or not.
void viewer_texture_bridge_see_through(FlEngine* engine, gboolean on);
