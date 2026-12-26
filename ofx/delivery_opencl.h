#pragma once
#include "vulkan_frame.h"
#define CL_TARGET_OPENCL_VERSION 300
#include <CL/cl.h>
#include <CL/cl_ext.h>
#include <stdexcept>
#include <string>
#include <vector>
#include <algorithm>

// Uses the host's context and queue. No NVIDIA API or separate OpenCL context.
class OpenCLDelivery {
#define CL_CALLS(X) \
 X(clGetCommandQueueInfo) X(clGetDeviceInfo) X(clGetExtensionFunctionAddressForPlatform) \
 X(clCreateProgramWithSource) X(clBuildProgram) X(clGetProgramBuildInfo) X(clCreateKernel) \
 X(clSetKernelArg) X(clEnqueueNDRangeKernel) X(clWaitForEvents) X(clReleaseEvent) \
 X(clReleaseKernel) X(clReleaseProgram) X(clReleaseMemObject) X(clCreateBuffer)
#define DECLARE(name) decltype(&name) name##_{};
    CL_CALLS(DECLARE)
#undef DECLARE
    decltype(&clCreateBufferWithProperties) createBuffer{};
    clEnqueueAcquireExternalMemObjectsKHR_fn acquire{};
    clEnqueueReleaseExternalMemObjectsKHR_fn release{};
    HMODULE library{};
    bool ready{};
    cl_context context{};
    cl_device_id device{};
    cl_program program{};
    cl_kernel kernel{};
    bool canImport{};
    unsigned char adapter[CL_UUID_SIZE_KHR]{};
    static void check(cl_int status) {
        if(status!=CL_SUCCESS) throw std::runtime_error("OpenCL frame delivery failed ("+std::to_string(status)+").");
    }
    void initialize(cl_command_queue queue) {
        if(!queue || !available()) throw std::runtime_error("Resolve supplied no OpenCL queue.");
        cl_context owner{};cl_device_id target{};
        check(clGetCommandQueueInfo_(queue,CL_QUEUE_CONTEXT,sizeof(owner),&owner,nullptr));
        check(clGetCommandQueueInfo_(queue,CL_QUEUE_DEVICE,sizeof(target),&target,nullptr));
        if(context==owner && device==target && kernel) return;
        reset();context=owner;device=target;
        cl_platform_id platform{};
        check(clGetDeviceInfo_(device,CL_DEVICE_PLATFORM,sizeof(platform),&platform,nullptr));
        acquire=reinterpret_cast<clEnqueueAcquireExternalMemObjectsKHR_fn>(clGetExtensionFunctionAddressForPlatform_(platform,"clEnqueueAcquireExternalMemObjectsKHR"));
        release=reinterpret_cast<clEnqueueReleaseExternalMemObjectsKHR_fn>(clGetExtensionFunctionAddressForPlatform_(platform,"clEnqueueReleaseExternalMemObjectsKHR"));
        size_t bytes{};
        if(createBuffer && acquire && release && clGetDeviceInfo_(device,CL_DEVICE_EXTERNAL_MEMORY_IMPORT_HANDLE_TYPES_KHR,0,nullptr,&bytes)==CL_SUCCESS && bytes && bytes%sizeof(cl_external_memory_handle_type_khr)==0) {
            std::vector<cl_external_memory_handle_type_khr> types(bytes/sizeof(cl_external_memory_handle_type_khr));
            check(clGetDeviceInfo_(device,CL_DEVICE_EXTERNAL_MEMORY_IMPORT_HANDLE_TYPES_KHR,bytes,types.data(),nullptr));
            canImport = std::find(types.begin(), types.end(), CL_EXTERNAL_MEMORY_HANDLE_OPAQUE_WIN32_KHR) != types.end()
                && clGetDeviceInfo_(device, CL_DEVICE_UUID_KHR, sizeof(adapter), adapter, nullptr) == CL_SUCCESS;
        }
        const char* source=R"cl(
__kernel void deliver(__global const uchar4* source, __global float4* output, uint width, uint height,
    int4 bounds, int4 rod, int stride, uint pitch, uint bgra) {
    int x=bounds.x+(int)get_global_id(0), y=bounds.y+(int)get_global_id(1);
    int sx=clamp((int)(((2L*(x-rod.x)+1)*width)/(2L*(rod.z-rod.x))),0,(int)width-1);
    int sy=clamp((int)(((2L*(rod.w-y)-1)*height)/(2L*(rod.w-rod.y))),0,(int)height-1);
    uchar4 p=source[(size_t)sy*(pitch/4)+sx];
    float4 pixel=convert_float4(bgra ? p.zyxw : p)/255.0f;
    __global float4* row=(__global float4*)((__global char*)output+(long)(y-bounds.y)*stride);
    row[x-bounds.x]=pixel;
})cl";
        cl_int status{};program=clCreateProgramWithSource_(context,1,&source,nullptr,&status);check(status);
        status=clBuildProgram_(program,1,&device,"-cl-std=CL1.2",nullptr,nullptr);
        if(status!=CL_SUCCESS){size_t size{};clGetProgramBuildInfo_(program,device,CL_PROGRAM_BUILD_LOG,0,nullptr,&size);std::string log(size,0);clGetProgramBuildInfo_(program,device,CL_PROGRAM_BUILD_LOG,size,log.data(),nullptr);throw std::runtime_error("OpenCL delivery kernel: "+log);}
        kernel=clCreateKernel_(program,"deliver",&status);check(status);
    }
public:
    bool available() {
        if(library) return ready;
        library=LoadLibraryExW(L"OpenCL.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(!library) return false;
#define LOAD(name) name##_=reinterpret_cast<decltype(name##_)>(GetProcAddress(library,#name)); if(!name##_) return false;
        CL_CALLS(LOAD)
#undef LOAD
        createBuffer=reinterpret_cast<decltype(createBuffer)>(GetProcAddress(library,"clCreateBufferWithProperties"));
        ready=true;return true;
    }
    static bool supported(){OpenCLDelivery candidate;return candidate.available();}
    ~OpenCLDelivery(){reset();if(library)FreeLibrary(library);}
    void reset() {
        if(kernel)clReleaseKernel_(kernel);
        if(program)clReleaseProgram_(program);
        kernel=nullptr;program=nullptr;context=nullptr;device=nullptr;canImport=false;
    }
    bool canShare(void* queue){initialize((cl_command_queue)queue);return canImport;}
    void copy(const VulkanFrame& frame,unsigned width,unsigned height,const unsigned char* pixels,
              void* output,int* bounds,int* rod,int stride,void* rawQueue) {
        auto queue=static_cast<cl_command_queue>(rawQueue);initialize(queue);
        cl_uint pitch=frame.memory ? frame.rowBytes : width*4;
        cl_uint bgra=frame.memory != nullptr;
        size_t bytes=size_t(pitch)*height;cl_int status{};cl_mem input{};
        if(frame.memory) {
            if(!canImport)throw std::runtime_error("The OpenCL device cannot import Vulkan buffers.");
            frame.checkAdapter(adapter);
            cl_mem_properties properties[]{CL_MEM_DEVICE_HANDLE_LIST_KHR, reinterpret_cast<cl_mem_properties>(device),
                CL_MEM_DEVICE_HANDLE_LIST_END_KHR, CL_EXTERNAL_MEMORY_HANDLE_OPAQUE_WIN32_KHR,
                reinterpret_cast<cl_mem_properties>(frame.memory),0};
            input=createBuffer(context,properties,CL_MEM_READ_ONLY,bytes,nullptr,&status);
        } else {
            if(!pixels)throw std::runtime_error("Missing input pixels.");
            input=clCreateBuffer_(context,CL_MEM_READ_ONLY|CL_MEM_COPY_HOST_PTR,bytes,const_cast<unsigned char*>(pixels),&status);
        }
        check(status);
        cl_event acquired{},drawn{},released{};
        try {
            size_t sizes[]{sizeof(input),sizeof(cl_mem),sizeof(width),sizeof(height),sizeof(int)*4,sizeof(int)*4,sizeof(stride),sizeof(pitch),sizeof(bgra)};
            const void* args[]{&input,&output,&width,&height,bounds,rod,&stride,&pitch,&bgra};
            for(cl_uint i=0;i<9;++i)check(clSetKernelArg_(kernel,i,sizes[i],args[i]));
            if(frame.memory)check(acquire(queue,1,&input,0,nullptr,&acquired));
            size_t extent[]{size_t(bounds[2]-bounds[0]),size_t(bounds[3]-bounds[1])};
            check(clEnqueueNDRangeKernel_(queue,kernel,2,nullptr,extent,nullptr,acquired?1:0,acquired?&acquired:nullptr,&drawn));
            if(frame.memory)check(release(queue,1,&input,1,&drawn,&released));
            check(clWaitForEvents_(1,released?&released:&drawn));
        } catch(...) {
            if(acquired && !released)release(queue,1,&input,drawn?1:0,drawn?&drawn:nullptr,&released);
            if(released)clWaitForEvents_(1,&released);
            if(acquired)clReleaseEvent_(acquired);if(drawn)clReleaseEvent_(drawn);if(released)clReleaseEvent_(released);
            clReleaseMemObject_(input);throw;
        }
        if(acquired)clReleaseEvent_(acquired);if(drawn)clReleaseEvent_(drawn);if(released)clReleaseEvent_(released);
        clReleaseMemObject_(input);
    }
#undef CL_CALLS
};
