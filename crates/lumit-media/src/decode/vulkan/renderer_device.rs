use crate::MediaError;
use rsmpeg::{avutil::AVHWDeviceContext, ffi};
use std::ffi::{c_char, c_void, CStr};

use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

#[derive(Clone)]
pub struct MediaDevice(Arc<Device>);

struct Device {
    context: Mutex<AVHWDeviceContext>,
    operations: u32,
}

type Entry = (usize, Option<Weak<Device>>);
static DEVICES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static READY: Condvar = Condvar::new();
struct Opening(usize);

impl Opening {
    fn begin(key: usize) -> Result<Self, MediaDevice> {
        let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            devices.retain(|(_, entry)| entry.as_ref().is_none_or(|weak| weak.strong_count() > 0));
            let Some((_, entry)) = devices.iter().find(|(id, _)| *id == key) else {
                devices.push((key, None));
                return Ok(Self(key));
            };
            if let Some(weak) = entry {
                if let Some(device) = weak.upgrade() {
                    return Err(MediaDevice(device));
                }
                continue;
            }
            devices = READY.wait(devices).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish(self, device: AVHWDeviceContext, operations: u32) -> MediaDevice {
        let shared = Arc::new(Device {
            context: Mutex::new(device),
            operations,
        });
        let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, entry)) = devices.iter_mut().find(|(id, _)| *id == self.0) {
            *entry = Some(Arc::downgrade(&shared));
        }
        drop(devices);
        MediaDevice(shared)
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        DEVICES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(id, entry)| *id != self.0 || entry.is_some());
        READY.notify_all();
    }
}

impl MediaDevice {
    pub fn reference(&self) -> AVHWDeviceContext {
        self.0
            .context
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn for_cpu_reader() -> Option<Self> {
        let devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        devices
            .iter()
            .rev()
            .find_map(|(_, weak)| weak.as_ref()?.upgrade())
            .map(Self)
    }

    fn of(context: &AVHWDeviceContext) -> Option<Self> {
        let devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut open = devices
            .iter()
            .filter_map(|(_, weak)| weak.as_ref()?.upgrade())
            .map(Self);
        open.find(|device| device.reference().data == context.data)
    }
}

pub(in crate::decode) fn has_switched_on(
    context: &AVHWDeviceContext,
    codec: ffi::AVCodecID,
) -> bool {
    MediaDevice::of(context).is_none_or(|device| covers(device.0.operations, codec))
}

fn covers(operations: u32, codec: ffi::AVCodecID) -> bool {
    let bit = match codec {
        ffi::AV_CODEC_ID_H264 => 1,
        ffi::AV_CODEC_ID_HEVC => 2,
        ffi::AV_CODEC_ID_AV1 => 4,
        ffi::AV_CODEC_ID_VP9 => 8,
        _ => return false,
    };
    operations & bit != 0
}

pub struct Handles<'a> {
    pub loader: *const c_void,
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
        loader: *const c_void,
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
/// `loader` is `vkGetInstanceProcAddr` from a loader that never closes.
/// Queue zero in both named families belongs exclusively to FFmpeg. Timeline
/// semaphores, synchronization2 and sampler YCbCr conversion must be enabled.
/// Holding `owner` must keep both the device and instance alive.
#[allow(unsafe_code)]
pub unsafe fn attach<T: Send + Sync + 'static>(
    handles: Handles<'_>,
    owner: T,
) -> Result<MediaDevice, MediaError> {
    let opening = match Opening::begin(handles.device as usize) {
        Ok(opening) => opening,
        Err(device) => return Ok(device),
    };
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
            handles.loader,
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
    Ok(opening.finish(device, handles.decode_operations))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_switched_off_on_the_card_is_not_opened_there() {
        let without_h264 = 2 | 8;
        assert!(!covers(without_h264, ffi::AV_CODEC_ID_H264));
        assert!(!covers(without_h264, ffi::AV_CODEC_ID_AV1));
        assert!(covers(without_h264, ffi::AV_CODEC_ID_HEVC));
        assert!(covers(without_h264, ffi::AV_CODEC_ID_VP9));
        assert!(!covers(u32::MAX, ffi::AV_CODEC_ID_PRORES));
    }
}
