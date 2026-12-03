# Resolve the shell per configuration, including multi-config Windows builds.
# Cargokit can build the matching bridge or the caller can provide one.
set(lumit_vulkan_shell_tool "${CMAKE_CURRENT_LIST_DIR}/desktop_shell.py")
set(lumit_shell_override "")
if(DEFINED ENV{LUMIT_VULKAN_FLUTTER_ENGINE})
  file(TO_CMAKE_PATH "$ENV{LUMIT_VULKAN_FLUTTER_ENGINE}" lumit_shell_override)
endif()
install(CODE "
  set(shell_args)
  if(NOT \"${lumit_shell_override}\" STREQUAL \"\")
    list(APPEND shell_args --engine \"${lumit_shell_override}\")
  endif()
  execute_process(COMMAND \"${Python3_EXECUTABLE}\" \"${lumit_vulkan_shell_tool}\" locate
    --mode \"\${CMAKE_INSTALL_CONFIG_NAME}\" \${shell_args}
    OUTPUT_VARIABLE shell OUTPUT_STRIP_TRAILING_WHITESPACE RESULT_VARIABLE status)
  if(NOT status EQUAL 0)
    message(FATAL_ERROR \"Build the Vulkan Flutter shell with flutter_ui/native/vulkan/desktop_shell.py build --mode \${CMAKE_INSTALL_CONFIG_NAME}\")
  endif()
  file(INSTALL DESTINATION \"\${CMAKE_INSTALL_PREFIX}/lib\" TYPE FILE FILES \"\${shell}\")
" COMPONENT Runtime)
