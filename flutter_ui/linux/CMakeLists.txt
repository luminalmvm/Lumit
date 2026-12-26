# Project-level configuration.
cmake_minimum_required(VERSION 3.13)
project(runner LANGUAGES CXX)

find_package(Python3 REQUIRED COMPONENTS Interpreter)
execute_process(COMMAND "${Python3_EXECUTABLE}" "${CMAKE_CURRENT_SOURCE_DIR}/../../scripts/prepare-crates.py"
  RESULT_VARIABLE lumit_crates_result)
if(NOT lumit_crates_result EQUAL 0)
  message(FATAL_ERROR "Unable to prepare Lumit's patched Cargo dependencies")
endif()

# The name of the executable created for the application. Change this to change
# the on-disk name of your application.
set(BINARY_NAME "lumit_flutter")
# The unique GTK application identifier for this application. See:
# https://wiki.gnome.org/HowDoI/ChooseApplicationID
set(APPLICATION_ID "io.github.luminalmvm.Lumit")

# Explicitly opt in to modern CMake behaviors to avoid warnings with recent
# versions of CMake.
cmake_policy(SET CMP0063 NEW)

# Load bundled libraries from the lib/ directory relative to the binary.
set(CMAKE_INSTALL_RPATH "$ORIGIN/lib")

# Root filesystem for cross-building.
if(FLUTTER_TARGET_PLATFORM_SYSROOT)
  set(CMAKE_SYSROOT ${FLUTTER_TARGET_PLATFORM_SYSROOT})
  set(CMAKE_FIND_ROOT_PATH ${CMAKE_SYSROOT})
  set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
  set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
  set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
  set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
endif()

# Define build configuration options.
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE "Debug" CACHE
    STRING "Flutter build mode" FORCE)
  set_property(CACHE CMAKE_BUILD_TYPE PROPERTY STRINGS
    "Debug" "Profile" "Release")
endif()

# Compilation settings that should be applied to most targets.
#
# Be cautious about adding new options here, as plugins use this function by
# default. In most cases, you should add new options to specific targets instead
# of modifying this function.
function(APPLY_STANDARD_SETTINGS TARGET)
  target_compile_features(${TARGET} PUBLIC cxx_std_14)
  target_compile_options(${TARGET} PRIVATE -Wall -Werror)
  target_compile_options(${TARGET} PRIVATE "$<$<NOT:$<CONFIG:Debug>>:-O3>")
  target_compile_definitions(${TARGET} PRIVATE "$<$<NOT:$<CONFIG:Debug>>:NDEBUG>")
endfunction()

# Flutter library and tool build rules.
set(FLUTTER_MANAGED_DIR "${CMAKE_CURRENT_SOURCE_DIR}/flutter")
add_subdirectory(${FLUTTER_MANAGED_DIR})

# System-level dependencies.
find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK REQUIRED IMPORTED_TARGET gtk+-3.0)

# Application build; see runner/CMakeLists.txt.
add_subdirectory("runner")

# Run the Flutter tool portions of the build. This must not be removed.
add_dependencies(${BINARY_NAME} flutter_assemble)

# Only the install-generated bundle's copy of the executable will launch
# correctly, since the resources must in the right relative locations. To avoid
# people trying to run the unbundled copy, put it in a subdirectory instead of
# the default top-level location.
set_target_properties(${BINARY_NAME}
  PROPERTIES
  RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/intermediates_do_not_run"
)


# Generated plugin build rules, which manage building the plugins and adding
# them to the application.
include(flutter/generated_plugins.cmake)

set_property(TARGET desktop_drop_plugin PROPERTY SOURCES
  "${CMAKE_CURRENT_SOURCE_DIR}/runner/file_drop.cc")
target_include_directories(desktop_drop_plugin PRIVATE
  "$<TARGET_PROPERTY:desktop_drop_plugin,INTERFACE_INCLUDE_DIRECTORIES>")


# === Installation ===
# By default, "installing" just makes a relocatable bundle in the build
# directory.
set(BUILD_BUNDLE_DIR "${PROJECT_BINARY_DIR}/bundle")
if(CMAKE_INSTALL_PREFIX_INITIALIZED_TO_DEFAULT)
  set(CMAKE_INSTALL_PREFIX "${BUILD_BUNDLE_DIR}" CACHE PATH "..." FORCE)
endif()

# Start with a clean build bundle directory every time.
install(CODE "
  file(REMOVE_RECURSE \"${BUILD_BUNDLE_DIR}/\")
  " COMPONENT Runtime)

set(INSTALL_BUNDLE_DATA_DIR "${CMAKE_INSTALL_PREFIX}/data")
set(INSTALL_BUNDLE_LIB_DIR "${CMAKE_INSTALL_PREFIX}/lib")

install(TARGETS ${BINARY_NAME} RUNTIME DESTINATION "${CMAKE_INSTALL_PREFIX}"
  COMPONENT Runtime)

install(TARGETS lumit_extension_views LIBRARY DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

install(FILES "${FLUTTER_ICU_DATA_FILE}" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
  COMPONENT Runtime)

include("${CMAKE_CURRENT_SOURCE_DIR}/../native/vulkan/install_shell.cmake")

foreach(bundled_library ${PLUGIN_BUNDLED_LIBRARIES})
  install(FILES "${bundled_library}"
    DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
    COMPONENT Runtime)
endforeach(bundled_library)

# Copy the native assets provided by the build.dart from all packages.
set(NATIVE_ASSETS_DIR "${PROJECT_BUILD_DIR}native_assets/linux/")
install(DIRECTORY "${NATIVE_ASSETS_DIR}"
   DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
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
if(NOT CMAKE_BUILD_TYPE MATCHES "Debug")
  install(FILES "${AOT_LIBRARY}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
    COMPONENT Runtime)
endif()

# === The plugin brokers ===
# The second processes plugins live in (docs/12 §2.3): OFX ones per bundle, CLAP
# ones per module. `lumit-media-broker` is the process an Illustrator file is
# read in. They go beside the runner, which is where each host
# looks for its own and what `install.sh` copies wholesale.
set(LUMIT_WORKSPACE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../..")
if(CMAKE_BUILD_TYPE MATCHES "Debug")
  set(LUMIT_CARGO_DIR "debug")
  set(LUMIT_CARGO_RELEASE "")
else()
  set(LUMIT_CARGO_DIR "release")
  set(LUMIT_CARGO_RELEASE "--release")
endif()
set(LUMIT_CARGO_TARGET_DIR "${LUMIT_WORKSPACE_DIR}/target")
if(DEFINED ENV{CARGO_TARGET_DIR})
  get_filename_component(LUMIT_CARGO_TARGET_DIR "$ENV{CARGO_TARGET_DIR}" ABSOLUTE
    BASE_DIR "${LUMIT_WORKSPACE_DIR}")
endif()
set(LUMIT_PROGRAMS_DIR "${LUMIT_CARGO_TARGET_DIR}/${LUMIT_CARGO_DIR}")
if(DEFINED ENV{LUMIT_PREBUILT_BRIDGE})
  get_filename_component(LUMIT_PROGRAMS_DIR "$ENV{LUMIT_PREBUILT_BRIDGE}" DIRECTORY)
else()
  add_custom_target(lumit_brokers ALL
    COMMAND cargo build -p lumit-ofx-broker -p lumit-aplug-broker -p lumit-media-broker -p lumit-cli ${LUMIT_CARGO_RELEASE}
    WORKING_DIRECTORY "${LUMIT_WORKSPACE_DIR}"
    VERBATIM
    COMMENT "Building the plugin brokers")
  add_dependencies(${BINARY_NAME} lumit_brokers)
endif()
foreach(broker lumit-ofx-broker lumit-aplug-broker lumit-media-broker)
  install(PROGRAMS "${LUMIT_PROGRAMS_DIR}/${broker}"
    DESTINATION "${CMAKE_INSTALL_PREFIX}"
    COMPONENT Runtime)
endforeach()
# The command line goes with them. It runs from liblumit_bridge.so in lib/,
# which finds FFmpeg there through its own rpath.
install(PROGRAMS "${LUMIT_PROGRAMS_DIR}/lumit-cli"
  DESTINATION "${CMAKE_INSTALL_PREFIX}"
  COMPONENT Runtime)
