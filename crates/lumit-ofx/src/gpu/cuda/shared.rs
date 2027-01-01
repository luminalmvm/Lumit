use super::super::shared::{raw, SharedHandle};
use super::*;
use std::ffi::c_void;
#[cfg(windows)]
const HANDLE_TYPE: u32 = 2;
#[cfg(target_os = "linux")]
const HANDLE_TYPE: u32 = 1;

#[repr(C)]
struct Import {
    kind: i32,
    handle: *mut c_void,
    name: *const c_void,
    size: u64,
    flags: u32,
    reserved: [u32; 16],
}
#[repr(C)]
struct Buffer {
    offset: u64,
    size: u64,
    flags: u32,
    reserved: [u32; 16],
}
type Destroy = unsafe extern "system" fn(usize) -> i32;

type FreeRange = unsafe extern "system" fn(CuDevicePtr, usize) -> CuResult;

enum Backing {
    External {
        destroy: Destroy,
        object: usize,
    },
    Virtual {
        unmap: FreeRange,
        free: FreeRange,
        bytes: usize,
    },
}

#[repr(C)]
#[derive(Default)]
struct Allocation {
    kind: u32,
    handles: u32,
    location: i32,
    device: CuDevice,
    metadata: *mut c_void,
    flags: [u8; 8],
}

#[repr(C)]
struct Access {
    location: i32,
    device: CuDevice,
    flags: u32,
}

pub(crate) struct Mapping {
    cuda: &'static Cuda,
    backing: Backing,
    pub(crate) base: usize,
}
impl Mapping {
    pub(crate) fn open(
        handle: SharedHandle,
        uuid: [u8; 16],
        allocation: u64,
        size: u64,
    ) -> Option<Self> {
        let card = super::super::CARD.get()?;
        let cuda = card.cuda.get(|| Cuda::open(card.adapter.as_deref()))?;
        cuda.make_current().ok()?;
        let lib = &cuda.driver._library;
        unsafe {
            let id: unsafe extern "system" fn(*mut u8, CuDevice) -> i32 =
                symbol(lib, b"cuDeviceGetUuid\0")?;
            let mut actual = [0; 16];
            if id(actual.as_mut_ptr(), cuda.device) != 0 || actual != uuid {
                return None;
            }
            if let Some(mapping) =
                Self::map_device(cuda, &handle, usize::try_from(allocation).ok()?)
            {
                return Some(mapping);
            }
            let import: unsafe extern "system" fn(*mut usize, *const Import) -> i32 =
                symbol(lib, b"cuImportExternalMemory\0")?;
            let map: unsafe extern "system" fn(*mut u64, usize, *const Buffer) -> i32 =
                symbol(lib, b"cuExternalMemoryGetMappedBuffer\0")?;
            let destroy: Destroy = symbol(lib, b"cuDestroyExternalMemory\0")?;
            let desc = Import {
                kind: HANDLE_TYPE as i32,
                handle: raw(&handle) as *mut c_void,
                name: std::ptr::null(),
                size: allocation,
                flags: 1,
                reserved: [0; 16],
            };
            let mut object = 0;
            if import(&mut object, &desc) != 0 {
                return None;
            }
            #[cfg(target_os = "linux")]
            let _ = std::os::fd::IntoRawFd::into_raw_fd(handle);
            let mut mapping = Self {
                cuda,
                backing: Backing::External { destroy, object },
                base: 0,
            };
            let mut ptr = 0;
            let buffer = Buffer {
                offset: 0,
                size,
                flags: 0,
                reserved: [0; 16],
            };
            if map(&mut ptr, object, &buffer) != 0 || ptr == 0 {
                return None;
            }
            mapping.base = usize::try_from(ptr).ok()?;
            Some(mapping)
        }
    }

    pub(crate) fn virtual_mapping(&self) -> bool {
        matches!(self.backing, Backing::Virtual { .. })
    }

    fn map_device(cuda: &'static Cuda, handle: &SharedHandle, bytes: usize) -> Option<Self> {
        const DEVICE: i32 = 1;
        const READ_WRITE: u32 = 3;
        let lib = &cuda.driver._library;
        unsafe {
            let import: unsafe extern "system" fn(*mut u64, *mut c_void, u32) -> CuResult =
                symbol(lib, b"cuMemImportFromShareableHandle\0")?;
            let release: unsafe extern "system" fn(u64) -> CuResult =
                symbol(lib, b"cuMemRelease\0")?;
            let properties: unsafe extern "system" fn(*mut Allocation, u64) -> CuResult =
                symbol(lib, b"cuMemGetAllocationPropertiesFromHandle\0")?;
            let granularity: unsafe extern "system" fn(
                *mut usize,
                *const Allocation,
                u32,
            ) -> CuResult = symbol(lib, b"cuMemGetAllocationGranularity\0")?;
            let reserve: unsafe extern "system" fn(
                *mut CuDevicePtr,
                usize,
                usize,
                CuDevicePtr,
                u64,
            ) -> CuResult = symbol(lib, b"cuMemAddressReserve\0")?;
            let free: FreeRange = symbol(lib, b"cuMemAddressFree\0")?;
            let map: unsafe extern "system" fn(CuDevicePtr, usize, usize, u64, u64) -> CuResult =
                symbol(lib, b"cuMemMap\0")?;
            let unmap: FreeRange = symbol(lib, b"cuMemUnmap\0")?;
            let access: unsafe extern "system" fn(
                CuDevicePtr,
                usize,
                *const Access,
                usize,
            ) -> CuResult = symbol(lib, b"cuMemSetAccess\0")?;
            let mut object = 0;
            if import(&mut object, raw(handle) as *mut c_void, HANDLE_TYPE) != 0 {
                return None;
            }
            let mut info = Allocation::default();
            let mut page = 0;
            let mut base = 0;
            if properties(&mut info, object) != 0
                || info.location != DEVICE
                || info.device != cuda.device
                || granularity(&mut page, &info, 0) != 0
                || !page.is_power_of_two()
                || !bytes.is_multiple_of(page)
                || reserve(&mut base, bytes, page, 0, 0) != 0
            {
                release(object);
                return None;
            }
            let status = map(base, bytes, 0, object, 0);
            release(object);
            if status != 0 {
                free(base, bytes);
                return None;
            }
            let target = Access {
                location: DEVICE,
                device: cuda.device,
                flags: READ_WRITE,
            };
            if access(base, bytes, &target, 1) != 0 || base == 0 || usize::try_from(base).is_err() {
                unmap(base, bytes);
                free(base, bytes);
                return None;
            }
            Some(Self {
                cuda,
                base: base as usize,
                backing: Backing::Virtual { unmap, free, bytes },
            })
        }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        if self.cuda.make_current().is_err() {
            return;
        }
        unsafe {
            match self.backing {
                Backing::External { destroy, object } => {
                    if self.base != 0 {
                        self.cuda.free(self.base)
                    }
                    destroy(object);
                }
                Backing::Virtual { unmap, free, bytes } => {
                    unmap(self.base as u64, bytes);
                    free(self.base as u64, bytes);
                }
            }
        }
    }
}
