#pragma once
#include "vulkan_frame.h"
#include <cuda.h>
#include <stdexcept>
#include <string>
#include <vector>

// Only pixel delivery. CUDA is loaded lazily; CPU hosts need no NVIDIA DLL.
class CudaDelivery {
#define CUDA_CALLS(X) \
 X(cuInit) X(cuCtxGetCurrent) X(cuCtxGetDevice) X(cuDeviceGetUuid_v2) X(cuCtxPushCurrent_v2) X(cuCtxPopCurrent_v2) \
 X(cuModuleLoadData) X(cuModuleUnload) X(cuModuleGetFunction) X(cuImportExternalMemory) \
 X(cuExternalMemoryGetMappedBuffer) X(cuDestroyExternalMemory) X(cuLaunchKernel) \
 X(cuStreamSynchronize) X(cuMemAlloc_v2) X(cuMemFree_v2) X(cuMemcpyHtoD_v2)
#define DECLARE(name) decltype(&name) name##_{};
    CUDA_CALLS(DECLARE)
#undef DECLARE
    HMODULE driver{};
    bool ready{};
    CUcontext owner{};
    CUmodule module{};
    CUuuid adapter{};
    CUfunction kernel{};
    static void check(CUresult result) {
        if(result!=CUDA_SUCCESS) throw std::runtime_error("CUDA frame delivery failed ("+std::to_string(int(result))+").");
    }
    void initialize() {
        CUcontext current{}; check(cuCtxGetCurrent_(&current));
        if(!current) throw std::runtime_error("Resolve supplied no CUDA context.");
        if(owner==current && kernel) return;
        reset(); owner=current;
        CUdevice device{};
        check(cuCtxGetDevice_(&device));
        check(cuDeviceGetUuid_v2_(&adapter, device));
        HMODULE binary{};
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS|GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            reinterpret_cast<LPCWSTR>(&supported),&binary);
        HRSRC entry=FindResourceW(binary,MAKEINTRESOURCEW(102),MAKEINTRESOURCEW(10));
        if(!entry) throw std::runtime_error("Missing GPU delivery kernel.");
        const auto data=static_cast<const char*>(LockResource(LoadResource(binary,entry)));
        std::string ptx(data,SizeofResource(binary,entry));
        check(cuModuleLoadData_(&module,ptx.c_str()));
        check(cuModuleGetFunction_(&kernel,module,"deliver"));
    }
public:
    bool available() {
        if(driver) return ready;
        driver=LoadLibraryExW(L"nvcuda.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!driver) return false;
#define LOAD(name) name##_=reinterpret_cast<decltype(name##_)>(GetProcAddress(driver,#name)); if(!name##_) return false;
        CUDA_CALLS(LOAD)
#undef LOAD
        ready=cuInit_(0)==CUDA_SUCCESS;
        return ready;
    }
    static bool supported() { CudaDelivery candidate; return candidate.available(); }
    ~CudaDelivery() { reset(); if(driver) FreeLibrary(driver); }
    void reset() {
        if(owner && cuCtxPushCurrent_v2_ && cuCtxPushCurrent_v2_(owner)==CUDA_SUCCESS) {
            if(module) cuModuleUnload_(module);
            CUcontext previous{}; cuCtxPopCurrent_v2_(&previous);
        }
        owner=nullptr; module=nullptr; kernel=nullptr;
    }
    void copy(const VulkanFrame& frame, unsigned width, unsigned height, void* output,
              int* bounds, int* rod, int stride, void* queue, const unsigned char* pixels) {
        initialize();
        auto stream=static_cast<CUstream>(queue);
        CUexternalMemory external{};
        CUdeviceptr input{};
        unsigned pitch = frame.memory ? frame.rowBytes : width * 4;
        unsigned bgra = frame.memory != nullptr;
        try {
            if (frame.memory) {
                frame.checkAdapter(adapter.bytes);
                CUDA_EXTERNAL_MEMORY_HANDLE_DESC desc{};
                desc.type=CU_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_WIN32;
                desc.handle.win32.handle=frame.memory;
                desc.size=frame.allocation;
                desc.flags=CUDA_EXTERNAL_MEMORY_DEDICATED;
                check(cuImportExternalMemory_(&external,&desc));
                CUDA_EXTERNAL_MEMORY_BUFFER_DESC region{};
                region.size=size_t(pitch)*height;
                check(cuExternalMemoryGetMappedBuffer_(&input,external,&region));
            } else if (pixels) {
                size_t bytes=size_t(pitch)*height;
                check(cuMemAlloc_v2_(&input,bytes));
                check(cuMemcpyHtoD_v2_(input,pixels,bytes));
            }
            void* args[]{&input,&output,&width,&height,bounds,rod,&stride,&pitch,&bgra};
            check(cuLaunchKernel_(kernel,(bounds[2]-bounds[0]+15)/16,(bounds[3]-bounds[1]+15)/16,1,
                16,16,1,0,stream,args,nullptr));
            check(cuStreamSynchronize_(stream));
        } catch(...) {
            cuStreamSynchronize_(stream);
            if(input) cuMemFree_v2_(input);
            if(external) cuDestroyExternalMemory_(external);
            throw;
        }
        if(input) cuMemFree_v2_(input);
        if(external) cuDestroyExternalMemory_(external);
    }
#undef CUDA_CALLS
};
