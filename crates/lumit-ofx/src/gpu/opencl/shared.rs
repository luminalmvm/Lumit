use super::super::shared::{raw, SharedHandle};
use super::*;
use std::mem::size_of_val;

#[cfg(windows)]
const HANDLE_TYPE: ClUint = 0x2061;
#[cfg(target_os = "linux")]
const HANDLE_TYPE: ClUint = 0x2060;
const DEVICE_UUID: ClUint = 0x106A;
const IMPORT_TYPES: ClUint = 0x204F;
const BUFFER_REGION: ClUint = 0x1220;

type Transfer = unsafe extern "system" fn(
    ClHandle,
    ClUint,
    *const ClHandle,
    ClUint,
    *const ClHandle,
    *mut ClHandle,
) -> ClInt;
type Create = unsafe extern "system" fn(
    ClHandle,
    *const u64,
    u64,
    usize,
    *mut c_void,
    *mut ClInt,
) -> ClHandle;
type Region =
    unsafe extern "system" fn(ClHandle, u64, ClUint, *const [usize; 2], *mut ClInt) -> ClHandle;

pub(crate) struct Mapping {
    cl: &'static OpenCl,
    buffer: ClHandle,
    planes: Vec<ClHandle>,
    release: Option<Transfer>,
}

impl OpenCl {
    fn supports_import(&self, uuid: [u8; 16]) -> bool {
        let mut actual = [0u8; 16];
        let mut kinds = [0u32; 32];
        let mut written = 0;
        unsafe {
            (self.api.get_device_info)(
                self.device,
                DEVICE_UUID,
                actual.len(),
                actual.as_mut_ptr().cast(),
                &mut written,
            ) == 0
                && written == actual.len()
                && actual == uuid
                && (self.api.get_device_info)(
                    self.device,
                    IMPORT_TYPES,
                    size_of_val(&kinds),
                    kinds.as_mut_ptr().cast(),
                    &mut written,
                ) == 0
                && kinds.contains(&HANDLE_TYPE)
        }
    }

    fn transfer(&self, name: &std::ffi::CStr) -> Option<Transfer> {
        unsafe {
            let lookup: unsafe extern "system" fn(ClHandle, *const c_char) -> *mut c_void = symbol(
                &self.api._library,
                b"clGetExtensionFunctionAddressForPlatform\0",
            )?;
            let address = lookup(self.platform, name.as_ptr());
            if address.is_null() {
                return None;
            }
            Some(std::mem::transmute::<*mut c_void, Transfer>(address))
        }
    }
}

impl Mapping {
    pub(crate) fn open(
        handle: SharedHandle,
        uuid: [u8; 16],
        allocation: u64,
        size: u64,
        stride: u64,
    ) -> Option<Self> {
        let card = super::super::CARD.get()?;
        let cl = card.opencl.get(|| OpenCl::open(card.adapter.as_deref()))?;
        if !cl.supports_import(uuid) {
            return None;
        }
        let acquire = cl.transfer(c"clEnqueueAcquireExternalMemObjectsKHR")?;
        let release = cl.transfer(c"clEnqueueReleaseExternalMemObjectsKHR")?;
        let bytes = usize::try_from(allocation).ok()?;
        let step = usize::try_from(stride).ok()?;
        let mut code = 0;
        let properties = [u64::from(HANDLE_TYPE), raw(&handle) as u64, 0];
        unsafe {
            let create: Create = symbol(&cl.api._library, b"clCreateBufferWithProperties\0")?;
            let region: Region = symbol(&cl.api._library, b"clCreateSubBuffer\0")?;
            let buffer = create(
                cl.context,
                properties.as_ptr(),
                MEM_READ_WRITE,
                bytes,
                std::ptr::null_mut(),
                &mut code,
            );
            if code != 0 || buffer.is_null() {
                return None;
            }
            #[cfg(target_os = "linux")]
            let _ = std::os::fd::IntoRawFd::into_raw_fd(handle);
            let mut memory = Self {
                cl,
                buffer,
                planes: Vec::new(),
                release: None,
            };
            for origin in (0..size as usize).step_by(step) {
                let plane = region(
                    buffer,
                    MEM_READ_WRITE,
                    BUFFER_REGION,
                    &[origin, step],
                    &mut code,
                );
                if code != 0 || plane.is_null() {
                    return None;
                }
                memory.planes.push(plane);
            }
            if !memory.enqueue(acquire) {
                return None;
            }
            memory.release = Some(release);
            Some(memory)
        }
    }

    pub(crate) fn address(&self, index: usize) -> Option<usize> {
        self.planes.get(index).map(|p| *p as usize)
    }

    fn enqueue(&self, transfer: Transfer) -> bool {
        unsafe {
            transfer(
                self.cl.queue,
                1,
                &self.buffer,
                0,
                std::ptr::null(),
                std::ptr::null_mut(),
            ) == 0
        }
    }

    pub(crate) fn release(&mut self) -> bool {
        self.release
            .take()
            .is_none_or(|release| self.enqueue(release) && self.cl.finish().is_ok())
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        self.release();
        unsafe {
            for plane in self.planes.drain(..) {
                (self.cl.api.release_mem_object)(plane);
            }
            (self.cl.api.release_mem_object)(self.buffer);
        }
    }
}
