use super::*;
use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, OwnedHandle};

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

pub(crate) struct Mapping {
    cuda: &'static Cuda,
    destroy: Destroy,
    object: usize,
    pub(crate) base: usize,
}
impl Mapping {
    pub(crate) fn open(
        handle: &OwnedHandle,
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
            let import: unsafe extern "system" fn(*mut usize, *const Import) -> i32 =
                symbol(lib, b"cuImportExternalMemory\0")?;
            let map: unsafe extern "system" fn(*mut u64, usize, *const Buffer) -> i32 =
                symbol(lib, b"cuExternalMemoryGetMappedBuffer\0")?;
            let destroy: Destroy = symbol(lib, b"cuDestroyExternalMemory\0")?;
            let desc = Import {
                kind: 2,
                handle: handle.as_raw_handle(),
                name: std::ptr::null(),
                size: allocation,
                flags: 1,
                reserved: [0; 16],
            };
            let mut object = 0;
            if import(&mut object, &desc) != 0 {
                return None;
            }
            let mut mapping = Self {
                cuda,
                destroy,
                object,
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
}

impl Drop for Mapping {
    fn drop(&mut self) {
        if self.cuda.make_current().is_ok() {
            if self.base != 0 {
                self.cuda.free(self.base)
            }
            unsafe {
                (self.destroy)(self.object);
            }
        }
    }
}
