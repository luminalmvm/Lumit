use std::ffi::c_void;
use std::path::Path;

use libloading::Library;

pub(crate) struct Handle(*mut c_void);

impl Handle {
    #[cfg(target_os = "macos")]
    pub(crate) fn of(bundle: &Path, library: Library) -> (Self, Library) {
        use std::os::unix::ffi::OsStrExt;
        let path = bundle.as_os_str().as_bytes();
        let length = isize::try_from(path.len()).unwrap_or(0);
        // SAFETY: plain Core Foundation calls. `path` outlives the first, which
        // copies it, and the URL is checked, used and released once.
        let made = unsafe {
            let url =
                CFURLCreateFromFileSystemRepresentation(std::ptr::null(), path.as_ptr(), length, 1);
            if url.is_null() {
                std::ptr::null_mut()
            } else {
                let made = CFBundleCreate(std::ptr::null(), url);
                CFRelease(url);
                made
            }
        };
        (Self(made), library)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn of(_bundle: &Path, library: Library) -> (Self, Library) {
        let raw = libloading::os::unix::Library::from(library).into_raw();
        // SAFETY: the handle was taken out of the library just above, and only
        // the library made here will close it.
        let library = unsafe { libloading::os::unix::Library::from_raw(raw) };
        (Self(raw), library.into())
    }

    #[cfg(not(unix))]
    pub(crate) fn of(_bundle: &Path, library: Library) -> (Self, Library) {
        (Self(std::ptr::null_mut()), library)
    }

    pub(crate) fn get(&self) -> *mut c_void {
        self.0
    }
}

#[cfg(target_os = "macos")]
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the bundle `of` made, released once.
            unsafe { CFRelease(self.0) };
        }
    }
}

#[cfg(target_os = "macos")]
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: *const c_void,
        path: *const u8,
        length: isize,
        directory: u8,
    ) -> *const c_void;
    fn CFBundleCreate(allocator: *const c_void, url: *const c_void) -> *mut c_void;
    fn CFRelease(object: *const c_void);
}
