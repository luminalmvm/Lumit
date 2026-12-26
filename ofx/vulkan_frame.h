#pragma once
#include <windows.h>

#include <cstdint>
#include <cstring>
#include <stdexcept>

// The editor keeps this immutable Vulkan allocation alive until the next
// request on the same connection. The host imports its own NT handle.
struct VulkanFrame {
  HANDLE memory{};
  uint64_t allocation{};
  unsigned rowBytes{};
  unsigned char adapter[16]{};
  bool matches(const void* uuid) const {
    return std::memcmp(adapter, uuid, sizeof(adapter)) == 0;
  }
  void checkAdapter(const void* uuid) const {
    if (!matches(uuid))
      throw std::runtime_error("Lumit and Resolve need to use the same GPU for preview.");
  }
  VulkanFrame() = default;
  VulkanFrame(const VulkanFrame&) = delete;
  VulkanFrame& operator=(const VulkanFrame&) = delete;
  ~VulkanFrame() {
    if (memory) CloseHandle(memory);
  }
  void open(DWORD pid, const void* data, size_t length, unsigned w,
            unsigned h) {
    uint64_t fields[5]{};
    if (length != sizeof(fields))
      throw std::runtime_error("Invalid Vulkan frame descriptor.");
    std::memcpy(fields, data, length);
    const uint64_t pitch = (uint64_t(w) * 4 + 255) & ~uint64_t(255);
    if (!fields[0] || fields[2] != pitch || pitch > UINT32_MAX ||
        fields[1] < pitch * h)
      throw std::runtime_error("Invalid Vulkan frame allocation.");
    HANDLE process = OpenProcess(PROCESS_DUP_HANDLE, FALSE, pid);
    if (!process)
      throw std::runtime_error("Cannot open Lumit's GPU allocation.");
    BOOL ok = DuplicateHandle(
        process, reinterpret_cast<HANDLE>(uintptr_t(fields[0])),
        GetCurrentProcess(), &memory, 0, FALSE, DUPLICATE_SAME_ACCESS);
    CloseHandle(process);
    if (!ok) throw std::runtime_error("Cannot import Lumit's GPU allocation.");
    std::memcpy(adapter, fields + 3, sizeof(adapter));
    allocation = fields[1];
    rowBytes = static_cast<unsigned>(pitch);
  }
};
