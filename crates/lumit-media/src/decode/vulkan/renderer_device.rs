//! Attach FFmpeg to a renderer-owned logical device without exposing FFmpeg's
//! version-dependent Vulkan structures to graphics crates.
use crate::MediaError;
use rsmpeg::{avutil::AVHWDeviceContext, ffi};
use std::ffi::{c_char, c_void, CStr};

use std::sync::{Arc, Mutex, PoisonError, Weak};

/// FFmpeg serializes queue submissions per AVHWDeviceContext. All readers of a
/// renderer device must therefore reference the same FFmpeg context as well.
#[derive(Clone)]
pub struct MediaDevice(Arc<Mutex<AVHWDeviceContext>>);
type Entry = (usize, Weak<Mutex<AVHWDeviceContext>>);
static DEVICES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

impl MediaDevice {
    pub fn reference(&self) -> AVHWDeviceContext {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn for_cpu_reader() -> Option<Self> {
        let devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut active = devices.iter().filter_map(|(_, weak)| weak.upgrade());
        let device = active.next()?;
        // A non-rendering worker has no adapter identity when two projects
        // render on different devices. Its software path is unambiguous.
        active.next().is_none().then_some(Self(device))
    }
}

pub struct Handles<'a> {
    pub instance: *mut c_void,
    pub physical: *mut c_void,
    pub device: *mut c_void,
    pub core_features: *const c_void,
    pub version_features: [*const c_void; 3],
    pub expect_assume: bool,
    pub instance_extensions: &'a [&'static CStr],
    pub device_extensions: &'a [&'static CStr],
    pub graphics_family: u32,
    pub decode_family: u32,
    pub decode_operations: u32,
    pub encode_family: u32,
    pub encode_operations: u32,
}

extern "C" {
    fn lumit_vk_attach_device(
        reference: *mut ffi::AVBufferRef,
        instance: *mut c_void,
        physical: *mut c_void,
        device: *mut c_void,
        core: *const c_void,
        features11: *const c_void,
        features12: *const c_void,
        features13: *const c_void,
        expect_assume: bool,
        instance_extensions: *const *const c_char,
        instance_count: usize,
        device_extensions: *const *const c_char,
        device_count: usize,
        graphics: u32,
        decode: u32,
        operations: u32,
        encode: u32,
        encode_operations: u32,
        owner: *mut c_void,
        release: extern "C" fn(*mut c_void),
    ) -> i32;
}

/// # Safety
/// The handles and feature/extension lists must describe the same live device.
/// Queue zero in both named families belongs exclusively to FFmpeg. Timeline
/// semaphores, synchronization2 and sampler YCbCr conversion must be enabled.
/// Holding `owner` must keep both the device and instance alive.
#[allow(unsafe_code)]
pub unsafe fn attach<T: Send + Sync + 'static>(
    handles: Handles<'_>,
    owner: T,
) -> Result<MediaDevice, MediaError> {
    let key = handles.device as usize;
    let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
    devices.retain(|(_, weak)| weak.strong_count() > 0);
    if let Some(device) = devices
        .iter()
        .find(|(id, _)| *id == key)
        .and_then(|(_, weak)| weak.upgrade())
    {
        return Ok(MediaDevice(device));
    }
    extern "C" fn release<T>(raw: *mut c_void) {
        // SAFETY: the C device callback consumes this Box exactly once, after
        // the last decoder, frame and filter reference to the device is gone.
        unsafe { drop(Box::from_raw(raw.cast::<T>())) }
    }
    let mut device = AVHWDeviceContext::alloc(ffi::AV_HWDEVICE_TYPE_VULKAN);
    let names = |ext: &[&CStr]| ext.iter().map(|name| name.as_ptr()).collect::<Vec<_>>();
    let instance_ext = names(handles.instance_extensions);
    let device_ext = names(handles.device_extensions);
    let status = unsafe {
        lumit_vk_attach_device(
            device.as_mut_ptr(),
            handles.instance,
            handles.physical,
            handles.device,
            handles.core_features,
            handles.version_features[0],
            handles.version_features[1],
            handles.version_features[2],
            handles.expect_assume,
            instance_ext.as_ptr(),
            instance_ext.len(),
            device_ext.as_ptr(),
            device_ext.len(),
            handles.graphics_family,
            handles.decode_family,
            handles.decode_operations,
            handles.encode_family,
            handles.encode_operations,
            Box::into_raw(Box::new(owner)).cast(),
            release::<T>,
        )
    };
    if status < 0 {
        return Err(MediaError::Ffmpeg(format!(
            "initialize FFmpeg on the render device: {status}"
        )));
    }
    let shared = Arc::new(Mutex::new(device));
    devices.push((key, Arc::downgrade(&shared)));
    Ok(MediaDevice(shared))
}
