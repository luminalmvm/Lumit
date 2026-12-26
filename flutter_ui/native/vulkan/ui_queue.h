#pragma once

#ifndef VK_VERSION_1_0
#include <vulkan/vulkan.h>
#endif

#include <map>
#include <memory>
#include <mutex>

namespace lumit {
// Skia creates two contexts on the embedder queue. Its raster and resource
// threads can each submit or wait on it while the window presents. Vulkan
// requires these host calls to be serialized, even on a dedicated UI queue.
class UiQueue {
 public:
  using Lease = std::shared_ptr<UiQueue>;
  static Lease Open(VkQueue queue, PFN_vkQueueSubmit submit,
                    PFN_vkQueueWaitIdle wait, PFN_vkQueuePresentKHR present,
                    const void* gate = nullptr,
                    void (*acquire)(const void*) = nullptr,
                    void (*release)(const void*) = nullptr) {
    std::lock_guard<std::mutex> guard(Registry().lock);
    for (auto it = Registry().entries.begin();
         it != Registry().entries.end();) {
      if (it->second.expired())
        it = Registry().entries.erase(it);
      else
        ++it;
    }
    auto& weak = Registry().entries[queue];
    auto owner = weak.lock();
    if (!owner) {
      owner = Lease(new UiQueue(submit, wait, present));
      owner->gate_ = gate;
      owner->acquire_ = acquire;
      owner->release_ = release;
      weak = owner;
    }
    return owner;
  }
  static VKAPI_ATTR VkResult VKAPI_CALL Submit(VkQueue queue, uint32_t count,
                                               const VkSubmitInfo* info,
                                               VkFence fence) {
    auto owner = Find(queue);
    if (!owner) return VK_ERROR_DEVICE_LOST;
    Guard guard(*owner);
    return owner->submit_(queue, count, info, fence);
  }
  static VKAPI_ATTR VkResult VKAPI_CALL Wait(VkQueue queue) {
    auto owner = Find(queue);
    if (!owner) return VK_ERROR_DEVICE_LOST;
    Guard guard(*owner);
    return owner->wait_(queue);
  }
  static VKAPI_ATTR VkResult VKAPI_CALL Present(VkQueue queue,
                                                const VkPresentInfoKHR* info) {
    auto owner = Find(queue);
    if (!owner || !owner->present_) return VK_ERROR_INITIALIZATION_FAILED;
    Guard guard(*owner);
    return owner->present_(queue, info);
  }

 private:
  UiQueue(PFN_vkQueueSubmit submit, PFN_vkQueueWaitIdle wait,
          PFN_vkQueuePresentKHR present)
      : submit_(submit), wait_(wait), present_(present) {}
  static Lease Find(VkQueue queue) {
    std::lock_guard<std::mutex> guard(Registry().lock);
    auto pos = Registry().entries.find(queue);
    return pos == Registry().entries.end() ? nullptr : pos->second.lock();
  }
  struct Queues {
    std::mutex lock;
    std::map<VkQueue, std::weak_ptr<UiQueue>> entries;
  };
  static Queues& Registry() {
    static auto* registry = new Queues;
    return *registry;
  }
  struct Guard {
    UiQueue& owner;
    explicit Guard(UiQueue& q) : owner(q) {
      if (q.gate_)
        q.acquire_(q.gate_);
      else
        q.lock_.lock();
    }
    ~Guard() {
      if (owner.gate_)
        owner.release_(owner.gate_);
      else
        owner.lock_.unlock();
    }
  };
  const void* gate_{};
  void (*acquire_)(const void*){};
  void (*release_)(const void*){};
  std::mutex lock_;
  PFN_vkQueueSubmit submit_;
  PFN_vkQueueWaitIdle wait_;
  PFN_vkQueuePresentKHR present_;
};
}  // namespace lumit
