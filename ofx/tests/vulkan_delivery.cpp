#define CL_USE_DEPRECATED_OPENCL_1_2_APIS
#include <cmath>
#include <cstdio>

#include "../delivery_gpu.h"
#include "../delivery_opencl.h"

namespace {
constexpr unsigned w = 65, h = 3;
void verify(const std::vector<float>& result) {
  for (unsigned y = 0; y < h; ++y) {
    for (unsigned x = 0; x < w; ++x) {
      unsigned expected[]{x + h - y - 1, (h - y - 1) * 70, x, 255};
      for (unsigned c = 0; c < 4; ++c)
        if (std::abs(result[(y * w + x) * 4 + c] * 255 - expected[c]) > .01f)
          throw std::runtime_error("Wrong pixel, row pitch, or channel order.");
    }
  }
}
void cuda_test(const VulkanFrame& picture) {
  CUdevice device{};
  CUcontext context{};
  CUdeviceptr output{};
  std::vector<float> result(w * h * 4);
  int devices{};
  if (cuInit(0) || cuDeviceGetCount(&devices))
    throw std::runtime_error("CUDA unavailable.");
  int i = 0;
  for (; i < devices; ++i) {
    CUuuid uuid{};
    if (!cuDeviceGet(&device, i) && !cuDeviceGetUuid(&uuid, device) &&
        picture.matches(uuid.bytes)) break;
  }
  if (i == devices ||
      cuDevicePrimaryCtxRetain(&context, device) || cuCtxSetCurrent(context) ||
      cuMemAlloc(&output, result.size() * sizeof(float)))
    throw std::runtime_error("CUDA test context unavailable.");
  {
    CudaDelivery delivery;
    if (!delivery.available())
      throw std::runtime_error("CUDA driver unavailable.");
    int bounds[]{0, 0, w, h};
    delivery.copy(picture, w, h, reinterpret_cast<void*>(output), bounds,
                  bounds, w * 16, nullptr, nullptr);
  }
  if (cuMemcpyDtoH(result.data(), output, result.size() * sizeof(float)))
    throw std::runtime_error("CUDA readback failed.");
  cuMemFree(output);
  cuDevicePrimaryCtxRelease(device);
  verify(result);
}
void opencl_test(const VulkanFrame& picture) {
  cl_uint count{};
  if (clGetPlatformIDs(0, nullptr, &count))
    throw std::runtime_error("OpenCL unavailable.");
  std::vector<cl_platform_id> platforms(count);
  clGetPlatformIDs(count, platforms.data(), nullptr);
  for (auto platform : platforms) {
    cl_uint n{};
    if (clGetDeviceIDs(platform, CL_DEVICE_TYPE_GPU, 0, nullptr, &n) || !n)
      continue;
    std::vector<cl_device_id> devices(n);
    if (clGetDeviceIDs(platform, CL_DEVICE_TYPE_GPU, n, devices.data(), nullptr))
      continue;
    const auto match = std::find_if(devices.begin(), devices.end(), [&](cl_device_id d) {
      unsigned char uuid[CL_UUID_SIZE_KHR]{};
      return !clGetDeviceInfo(d, CL_DEVICE_UUID_KHR, sizeof(uuid), uuid, nullptr)
          && picture.matches(uuid);
    });
    if (match == devices.end()) continue;
    cl_device_id device = *match;
    cl_int rc{};
    auto context = clCreateContext(nullptr, 1, &device, nullptr, nullptr, &rc);
    auto queue = clCreateCommandQueue(context, device, 0, &rc);
    bool imported = false;
    {
      OpenCLDelivery delivery;
      if (queue && delivery.canShare(queue)) {
        std::vector<float> result(w * h * 4);
        auto output =
            clCreateBuffer(context, CL_MEM_READ_WRITE,
                           result.size() * sizeof(float), nullptr, &rc);
        if (rc) throw std::runtime_error("OpenCL test allocation failed.");
        int bounds[]{0, 0, w, h};
        delivery.copy(picture, w, h, nullptr, output, bounds, bounds, w * 16,
                      queue);
        rc = clEnqueueReadBuffer(queue, output, CL_TRUE, 0,
                                 result.size() * sizeof(float), result.data(),
                                 0, nullptr, nullptr);
        clReleaseMemObject(output);
        if (rc) throw std::runtime_error("OpenCL readback failed.");
        verify(result);
        imported = true;
      }
    }
    if (queue) clReleaseCommandQueue(queue);
    if (context) clReleaseContext(context);
    if (imported) return;
  }
  throw std::runtime_error(
      "No OpenCL GPU supports opaque Win32 memory import.");
}
}  // namespace
int main(int argc, char** argv) {
  if (argc != 7) return 2;
  try {
    uint64_t desc[]{std::stoull(argv[2]), std::stoull(argv[3]),
                    std::stoull(argv[4]), std::stoull(argv[5]), std::stoull(argv[6])};
    VulkanFrame picture;
    picture.open(std::stoul(argv[1]), desc, sizeof(desc), w, h);
    unsigned char other[16]{};
    std::memcpy(other, picture.adapter, sizeof(other));
    other[0] ^= 1;
    bool refused = false;
    try {
      picture.checkAdapter(other);
    } catch (const std::runtime_error&) {
      refused = true;
    }
    if (!refused) throw std::runtime_error("Accepted a frame from another GPU.");
    cuda_test(picture);
    std::puts("CUDA imported Vulkan pixels across processes");
    opencl_test(picture);
    std::puts("OpenCL imported Vulkan pixels across processes");
    return 0;
  } catch (const std::exception& e) {
    std::fprintf(stderr, "%s\n", e.what());
    return 1;
  }
}
