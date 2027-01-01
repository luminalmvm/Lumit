use super::GpuApi;

pub(crate) type SharedHandle = lumit_core::fx::registry::working::SharedHandle;

#[cfg(windows)]
pub(super) fn raw(handle: &SharedHandle) -> usize {
    use std::os::windows::io::AsRawHandle;
    handle.as_raw_handle() as usize
}

#[cfg(target_os = "linux")]
pub(super) fn raw(handle: &SharedHandle) -> usize {
    use std::os::fd::AsRawFd;
    handle.as_raw_fd() as usize
}

pub(crate) enum Mapping {
    #[cfg(any(windows, target_os = "linux"))]
    Cuda(super::cuda::shared::Mapping),
    #[cfg(any(windows, target_os = "linux"))]
    OpenCl(super::opencl::shared::Mapping),
    #[cfg(target_os = "macos")]
    Metal(super::metal::shared::Mapping),
}

impl Mapping {
    pub(crate) fn open(
        api: GpuApi,
        handle: SharedHandle,
        uuid: [u8; 16],
        allocation: u64,
        size: u64,
        stride: u64,
    ) -> Option<Self> {
        match api {
            #[cfg(any(windows, target_os = "linux"))]
            GpuApi::Cuda => {
                super::cuda::shared::Mapping::open(handle, uuid, allocation, size).map(Self::Cuda)
            }
            #[cfg(any(windows, target_os = "linux"))]
            GpuApi::OpenCl => {
                super::opencl::shared::Mapping::open(handle, uuid, allocation, size, stride)
                    .map(Self::OpenCl)
            }
            #[cfg(target_os = "macos")]
            GpuApi::Metal => {
                super::metal::shared::Mapping::open(handle, uuid, allocation, size, stride)
                    .map(Self::Metal)
            }
            _ => None,
        }
    }

    pub(crate) fn address(&self, index: u64, _stride: u64) -> Option<usize> {
        match self {
            #[cfg(any(windows, target_os = "linux"))]
            Self::Cuda(memory) => memory
                .base
                .checked_add(usize::try_from(index.checked_mul(_stride)?).ok()?),
            #[cfg(any(windows, target_os = "linux"))]
            Self::OpenCl(memory) => memory.address(index as usize),
            #[cfg(target_os = "macos")]
            Self::Metal(memory) => memory.address(index as usize),
        }
    }

    pub(crate) fn release(self) -> Option<bool> {
        match self {
            #[cfg(any(windows, target_os = "linux"))]
            Self::Cuda(memory) => Some(memory.virtual_mapping()),
            #[cfg(any(windows, target_os = "linux"))]
            Self::OpenCl(mut memory) => memory.release().then_some(false),
            #[cfg(target_os = "macos")]
            Self::Metal(_) => Some(false),
        }
    }
}
