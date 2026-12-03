# The Flutter tooling requires that developers have CMake 3.10 or later
# installed. You should not increase this version, as doing so will cause
# the plugin to fail to compile for some customers of the plugin.
cmake_minimum_required(VERSION 3.10)

# Project-level configuration.
set(PROJECT_NAME "lumit_bridge")
project(${PROJECT_NAME} LANGUAGES CXX)

# A custom Vulkan shell and its Rust bridge are built together for the bundle.
if(DEFINED ENV{LUMIT_PREBUILT_BRIDGE})
  set(lumit_bridge_bundled_libraries "$ENV{LUMIT_PREBUILT_BRIDGE}" PARENT_SCOPE)
  return()
endif()

include("../cargokit/cmake/cargokit.cmake")
apply_cargokit(${PROJECT_NAME} ../../../crates/lumit-bridge lumit_bridge "")

# List of absolute paths to libraries that should be bundled with the plugin.
# This list could contain prebuilt libraries, or libraries created by an
# external build triggered from this build file.
set(lumit_bridge_bundled_libraries
  "${${PROJECT_NAME}_cargokit_lib}"
  PARENT_SCOPE
)
