use lumit_gpu::desktop_device::{DesktopDevice, DesktopDeviceInfo};

#[no_mangle]
pub unsafe extern "C" fn lumit_vulkan_open_desktop(
    out: *mut *const DesktopDeviceInfo,
) -> *mut DesktopDevice {
    if out.is_null() {
        return std::ptr::null_mut();
    }
    let cache = lumit_project::cache_dir().map(|directory| directory.join("pipelines"));
    let Ok(device) = DesktopDevice::open(cache) else {
        return std::ptr::null_mut();
    };
    let owned = Box::new(device);
    unsafe { out.write(&owned.info) };
    Box::into_raw(owned)
}

#[no_mangle]
pub unsafe extern "C" fn lumit_vulkan_close_desktop(device: *mut DesktopDevice) {
    if !device.is_null() {
        unsafe { drop(Box::from_raw(device)) };
    }
}

use lumit_render::vulkan_viewer::{acquire_after, DesktopImageInfo, DesktopImageLease};

#[no_mangle]
pub unsafe extern "C" fn lumit_vulkan_acquire_after_v1(
    token: u64,
    after: u64,
    out: *mut *const DesktopImageInfo,
) -> *mut DesktopImageLease {
    if out.is_null() {
        return std::ptr::null_mut();
    }
    let Some(frame) = acquire_after(token, after) else {
        return std::ptr::null_mut();
    };
    let owned = Box::new(frame);
    unsafe { out.write(&owned.info) };
    Box::into_raw(owned)
}
#[no_mangle]
pub unsafe extern "C" fn lumit_vulkan_release_frame(frame: *mut DesktopImageLease) {
    if !frame.is_null() {
        unsafe { drop(Box::from_raw(frame)) };
    }
}

#[no_mangle]
pub extern "C" fn lumit_vulkan_frame_reads(token: u64) -> u64 {
    lumit_render::vulkan_viewer::frame_reads(token)
}

#[no_mangle]
pub extern "C" fn lumit_vulkan_frame_event_v1(
    token: u64,
    ready: u64,
    kind: u32,
    micros: u64,
    acquire_us: u64,
) {
    lumit_render::vulkan_viewer::frame_event(token, ready, kind, micros, acquire_us);
}
