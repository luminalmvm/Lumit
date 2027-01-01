# The Flutter tooling requires that developers have a version of Visual Studio
# installed that includes CMake 3.14 or later. You should not increase this
# version, as doing so will cause the plugin to fail to compile for some
# customers of the plugin.
cmake_minimum_required(VERSION 3.14)

# The name must be `lumit_bridge` — the plugin's pubspec name, which
# `windows/flutter/generated_plugins.cmake` expects the `_bundled_libraries`
# variable below to be prefixed with.
#
# The crate path is *not* the same as the Linux sibling's. This file is reached
# through the generated symlink
# `windows/flutter/ephemeral/.plugin_symlinks/lumit_bridge`, and Win32
# canonicalises `..` *lexically*, so `..` walks back up that symlink path: 7
# levels reach the repository root, where `crates/` is.
set(PROJECT_NAME "lumit_bridge")
project(${PROJECT_NAME} LANGUAGES CXX)

# Development builds may supply the already built bridge, keeping Flutter's
# packaging separate from Cargo's shared target directory.
if(DEFINED ENV{LUMIT_PREBUILT_BRIDGE})
  set(lumit_bridge_bundled_libraries "$ENV{LUMIT_PREBUILT_BRIDGE}" PARENT_SCOPE)
  return()
endif()

include("../cargokit/cmake/cargokit.cmake")
apply_cargokit(${PROJECT_NAME} ../../../../../../../crates/lumit-bridge lumit_bridge "")

# List of absolute paths to libraries that should be bundled with the plugin.
# This list could contain prebuilt libraries, or libraries created by an
# external build triggered from this build file.
set(lumit_bridge_bundled_libraries
  "${${PROJECT_NAME}_cargokit_lib}"
  PARENT_SCOPE
)
