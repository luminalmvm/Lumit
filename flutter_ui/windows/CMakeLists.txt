# Project-level configuration.
cmake_minimum_required(VERSION 3.14)
project(lumit_flutter LANGUAGES CXX)

# The name of the executable created for the application. Change this to change
# the on-disk name of your application.
set(BINARY_NAME "lumit")

# Explicitly opt in to modern CMake behaviors to avoid warnings with recent
# versions of CMake.
cmake_policy(VERSION 3.14...3.25)

# Define build configuration option.
get_property(IS_MULTICONFIG GLOBAL PROPERTY GENERATOR_IS_MULTI_CONFIG)
if(IS_MULTICONFIG)
  set(CMAKE_CONFIGURATION_TYPES "Debug;Profile;Release"
    CACHE STRING "" FORCE)
else()
  if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
    set(CMAKE_BUILD_TYPE "Debug" CACHE
      STRING "Flutter build mode" FORCE)
    set_property(CACHE CMAKE_BUILD_TYPE PROPERTY STRINGS
      "Debug" "Profile" "Release")
  endif()
endif()
# Define settings for the Profile build mode.
set(CMAKE_EXE_LINKER_FLAGS_PROFILE "${CMAKE_EXE_LINKER_FLAGS_RELEASE}")
set(CMAKE_SHARED_LINKER_FLAGS_PROFILE "${CMAKE_SHARED_LINKER_FLAGS_RELEASE}")
set(CMAKE_C_FLAGS_PROFILE "${CMAKE_C_FLAGS_RELEASE}")
set(CMAKE_CXX_FLAGS_PROFILE "${CMAKE_CXX_FLAGS_RELEASE}")

# Use Unicode for all projects.
add_definitions(-DUNICODE -D_UNICODE)

# Visual Studio 18's standard library refuses <experimental/coroutine>, which
# the webview_windows plugin still includes, and this is the switch its own
# error names. A stopgap: the header is due to be removed outright, and the
# plugin has to move to <coroutine>, or be replaced, before it is.
add_definitions(-D_SILENCE_EXPERIMENTAL_COROUTINE_DEPRECATION_WARNINGS)

# Compilation settings that should be applied to most targets.
#
# Be cautious about adding new options here, as plugins use this function by
# default. In most cases, you should add new options to specific targets instead
# of modifying this function.
function(APPLY_STANDARD_SETTINGS TARGET)
  target_compile_features(${TARGET} PUBLIC cxx_std_17)
  target_compile_options(${TARGET} PRIVATE /W4 /WX /wd"4100")
  target_compile_options(${TARGET} PRIVATE /EHsc)
  target_compile_definitions(${TARGET} PRIVATE "_HAS_EXCEPTIONS=0")
  target_compile_definitions(${TARGET} PRIVATE "$<$<CONFIG:Debug>:_DEBUG>")
endfunction()

# Flutter library and tool build rules.
set(FLUTTER_MANAGED_DIR "${CMAKE_CURRENT_SOURCE_DIR}/flutter")
add_subdirectory(${FLUTTER_MANAGED_DIR})

# Application build; see runner/CMakeLists.txt.
add_subdirectory("runner")


# Generated plugin build rules, which manage building the plugins and adding
# them to the application.
include(flutter/generated_plugins.cmake)

# The libraries ship in lib\ rather than beside the exe, so the install folder
# is not a wall of DLLs. Windows only looks beside the exe for the ones named
# in its import table, so those are delay-loaded instead: nothing asks for
# them until main.cpp has added lib\ to the search path.
target_link_libraries(${BINARY_NAME} PRIVATE delayimp)
target_link_options(${BINARY_NAME} PRIVATE "/DELAYLOAD:flutter_windows.dll")
foreach(plugin ${FLUTTER_PLUGIN_LIST})
  target_link_options(${BINARY_NAME} PRIVATE
    "/DELAYLOAD:$<TARGET_FILE_NAME:${plugin}_plugin>")
endforeach(plugin)


# === Installation ===
# Support files are copied into place next to the executable, so that it can
# run in place. This is done instead of making a separate bundle (as on Linux)
# so that building and running from within Visual Studio will work.
set(BUILD_BUNDLE_DIR "$<TARGET_FILE_DIR:${BINARY_NAME}>")
# Make the "install" step default, as it's required to run.
set(CMAKE_VS_INCLUDE_INSTALL_TO_DEFAULT_BUILD 1)
if(CMAKE_INSTALL_PREFIX_INITIALIZED_TO_DEFAULT)
  set(CMAKE_INSTALL_PREFIX "${BUILD_BUNDLE_DIR}" CACHE PATH "..." FORCE)
endif()

set(INSTALL_BUNDLE_DATA_DIR "${CMAKE_INSTALL_PREFIX}/data")
set(INSTALL_BUNDLE_LIB_DIR "${CMAKE_INSTALL_PREFIX}/lib")

install(TARGETS ${BINARY_NAME} RUNTIME DESTINATION "${CMAKE_INSTALL_PREFIX}"
  COMPONENT Runtime)

install(FILES "${FLUTTER_ICU_DATA_FILE}" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
  COMPONENT Runtime)

# The icon the system's notifications wear (runner/notify.cpp), which has to be
# a file of its own.
install(FILES "runner/resources/app_icon.ico" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
  COMPONENT Runtime)

set(lumit_flutter_runtime "${FLUTTER_LIBRARY}")
if(DEFINED ENV{LUMIT_VULKAN_FLUTTER_ENGINE})
  if(NOT EXISTS "$ENV{LUMIT_VULKAN_FLUTTER_ENGINE}" OR NOT EXISTS "$ENV{LUMIT_PREBUILT_BRIDGE}")
    message(FATAL_ERROR "The desktop Vulkan package requires both a built Vulkan Flutter shell and LUMIT_PREBUILT_BRIDGE.")
  endif()
  set(lumit_flutter_runtime "$ENV{LUMIT_VULKAN_FLUTTER_ENGINE}")
endif()
install(FILES "${lumit_flutter_runtime}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

if(PLUGIN_BUNDLED_LIBRARIES)
  install(FILES "${PLUGIN_BUNDLED_LIBRARIES}"
    DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
    COMPONENT Runtime)
endif()

# Copy the native assets provided by the build.dart from all packages. These
# stay beside the exe: Dart opens them by a path worked out from where the exe
# is, not through the search path.
set(NATIVE_ASSETS_DIR "${PROJECT_BUILD_DIR}native_assets/windows/")
install(DIRECTORY "${NATIVE_ASSETS_DIR}"
   DESTINATION "${CMAKE_INSTALL_PREFIX}"
   COMPONENT Runtime)

# Fully re-copy the assets directory on each build to avoid having stale files
# from a previous install.
set(FLUTTER_ASSET_DIR_NAME "flutter_assets")
install(CODE "
  file(REMOVE_RECURSE \"${INSTALL_BUNDLE_DATA_DIR}/${FLUTTER_ASSET_DIR_NAME}\")
  " COMPONENT Runtime)
install(DIRECTORY "${PROJECT_BUILD_DIR}/${FLUTTER_ASSET_DIR_NAME}"
  DESTINATION "${INSTALL_BUNDLE_DATA_DIR}" COMPONENT Runtime)

# Install the AOT library on non-Debug builds only.
install(FILES "${AOT_LIBRARY}" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
  CONFIGURATIONS Profile;Release
  COMPONENT Runtime)

# === The plugin brokers ===
# Third-party plugins never load into Lumit's own process (docs/12 §2.3): OFX
# ones load into `lumit-ofx-broker`, one process per bundle, and CLAP ones into
# `lumit-aplug-broker`, one process per module. `lumit-media-broker` is the
# process an Illustrator file is read in. All three are spawned from
# beside the host's own executable. cargokit builds the bridge's cdylib and has
# no notion of a second binary, so the one command that builds these lives here —
# and they are installed next to the runner, which is where
# `broker_exe` (in each host crate) looks and where the Inno Setup script's
# recursive copy of the runner directory picks them up.
set(LUMIT_WORKSPACE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../..")
set(LUMIT_CARGO_TARGET_DIR "${LUMIT_WORKSPACE_DIR}/target")
if(DEFINED ENV{CARGO_TARGET_DIR})
  set(LUMIT_CARGO_TARGET_DIR "$ENV{CARGO_TARGET_DIR}")
endif()
#
# `--profile` rather than a conditional `--release`: the argument is always
# present and always non-empty, which a generator expression that sometimes
# expands to nothing is not. `dev` and `release` are Cargo's own names for the
# two profiles, and they are what `target/debug` and `target/release` below are.
if(NOT DEFINED ENV{LUMIT_PREBUILT_BRIDGE})
add_custom_target(lumit_brokers ALL
  COMMAND cargo build -p lumit-ofx-broker -p lumit-aplug-broker -p lumit-media-broker -p lumit-cli --profile "$<IF:$<CONFIG:Debug>,dev,release>"
  WORKING_DIRECTORY "${LUMIT_WORKSPACE_DIR}"
  VERBATIM
  COMMENT "Building the plugin brokers")
add_dependencies(${BINARY_NAME} lumit_brokers)
endif()

# Two rules per broker rather than a generator expression: `install` chooses by
# configuration, and Cargo's own output directory is `debug` or `release` with
# nothing in between (Flutter's Profile maps to Cargo's release, as it does for
# the bridge).
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/debug/lumit-ofx-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Debug
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/release/lumit-ofx-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Profile;Release
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/debug/lumit-aplug-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Debug
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/release/lumit-aplug-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Profile;Release
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/debug/lumit-media-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Debug
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/release/lumit-media-broker.exe"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  CONFIGURATIONS Profile;Release
  COMPONENT Runtime)

# The command line, lumit-cli, is built by the same command and goes in lib\
# beside lumit_bridge.dll, which it runs from, so Windows finds FFmpeg there
# too. It finds the brokers a folder up.
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/debug/lumit-cli.exe"
  DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  CONFIGURATIONS Debug
  COMPONENT Runtime)
install(PROGRAMS "${LUMIT_CARGO_TARGET_DIR}/release/lumit-cli.exe"
  DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  CONFIGURATIONS Profile;Release
  COMPONENT Runtime)
