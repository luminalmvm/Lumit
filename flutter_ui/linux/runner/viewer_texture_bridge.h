#pragma once
#include <flutter_linux/flutter_linux.h>

// Register this engine's Vulkan viewer mailbox with the Flutter messenger.
void viewer_texture_bridge_register(FlEngine* engine);
