//! VAAPI, which is how AMD and Intel cards encode on Linux. Unlike the other
//! hardware encoders it only takes frames that are already on the card, so
//! each frame is copied over after it is converted to NV12.

use crate::MediaError;
use rsmpeg::avcodec::{AVCodecContext, AVCodecParameters};
use rsmpeg::avutil::{AVDictionary, AVFrame, AVHWDeviceContext};
use rsmpeg::ffi;

pub(crate) fn attach(ctx: &mut AVCodecContext, width: i32, height: i32) -> Result<(), MediaError> {
    libva_loads()?;
    // Only the render node, so FFmpeg never falls back to libva's X11 half.
    let drm_only =
        cfg!(target_os = "linux").then(|| AVDictionary::new(c"connection_type", c"drm", 0));
    let device = AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_VAAPI, None, drm_only.as_ref(), 0)
        .map_err(|e| MediaError::Ffmpeg(format!("no VAAPI device: {e}")))?;
    let mut frames = device.hwframe_ctx_alloc();
    let pool = frames.data();
    pool.format = ffi::AV_PIX_FMT_VAAPI;
    pool.sw_format = ffi::AV_PIX_FMT_NV12;
    pool.width = width;
    pool.height = height;
    // FFmpeg's own VAAPI encode example uses 20, which covers what the
    // encoder holds on to between frames.
    pool.initial_pool_size = 20;
    frames
        .init()
        .map_err(|e| MediaError::Ffmpeg(format!("VAAPI frame pool: {e}")))?;
    ctx.set_pix_fmt(ffi::AV_PIX_FMT_VAAPI);
    ctx.set_hw_frames_ctx(frames);
    Ok(())
}

pub(crate) fn to_device(ctx: &mut AVCodecContext, frame: AVFrame) -> Result<AVFrame, MediaError> {
    let Some(mut frames) = ctx.hw_frames_ctx_mut() else {
        return Ok(frame);
    };
    let mut on_card = AVFrame::new();
    frames.get_buffer(&mut on_card)?;
    on_card.hwframe_transfer_data(&frame)?;
    Ok(on_card)
}

pub(crate) fn hevc_headers(packet: &[u8]) -> Option<Vec<u8>> {
    let starts: Vec<usize> = packet
        .windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [0, 0, 1])
        .map(|(at, _)| at)
        .collect();
    let mut headers = Vec::new();
    let mut found = [false; 3];
    for (n, &at) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(packet.len());
        let Some(mut unit) = packet.get(at + 3..end) else {
            continue;
        };
        while let [rest @ .., 0] = unit {
            unit = rest;
        }
        let kind = unit.first().map(|first| usize::from(first >> 1 & 0x3f));
        let Some(seen) = kind
            .and_then(|k| k.checked_sub(32))
            .and_then(|k| found.get_mut(k))
        else {
            continue;
        };
        if !std::mem::replace(seen, true) {
            headers.extend_from_slice(&[0, 0, 0, 1]);
            headers.extend_from_slice(unit);
        }
    }
    (found == [true; 3]).then_some(headers)
}

pub(crate) fn set_headers(par: &mut AVCodecParameters, headers: &[u8]) -> Result<(), MediaError> {
    let size = i32::try_from(headers.len())
        .map_err(|_| MediaError::Ffmpeg("stream header size".into()))?;
    let room = headers.len() + ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
    // SAFETY: the new buffer is `room` zeroed bytes from FFmpeg's allocator,
    // which `par` takes over once its old one is freed.
    #[allow(unsafe_code)]
    unsafe {
        let data = ffi::av_mallocz(room).cast::<u8>();
        if data.is_null() {
            return Err(MediaError::Ffmpeg("no memory for the stream header".into()));
        }
        std::ptr::copy_nonoverlapping(headers.as_ptr(), data, headers.len());
        let raw = par.as_mut_ptr();
        ffi::av_freep(std::ptr::addr_of_mut!((*raw).extradata).cast());
        (*raw).extradata = data;
        (*raw).extradata_size = size;
    }
    Ok(())
}

/// Whether libva is installed. The Linux FFmpeg build opens it through
/// stubs that abort the whole process when it is missing, rather than
/// failing the call, so this asks first.
pub(crate) fn libva_loads() -> Result<(), MediaError> {
    loads(&["libva.so.2", "libva-drm.so.2", "libdrm.so.2"])
        .map_err(|e| MediaError::Ffmpeg(format!("no VAAPI: {e}")))
}

#[cfg(target_os = "linux")]
pub(crate) fn loads(names: &[&str]) -> Result<(), String> {
    for name in names {
        // SAFETY: a driver library's load-time code only registers itself,
        // and the library is closed again straight away without calling
        // into it.
        #[allow(unsafe_code)]
        let loaded = unsafe { libloading::Library::new(name) };
        loaded.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn loads(_names: &[&str]) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_file_takes_the_headers_the_driver_wrote() {
        let vps = [0x40, 1, 0xaa];
        let sps = [0x42, 1, 0xbb, 0xcc];
        let pps = [0x44, 1, 0xdd];
        let long = |unit: &[u8]| [&[0, 0, 0, 1], unit].concat();
        let short = |unit: &[u8]| [&[0, 0, 1], unit].concat();
        let slice = long(&[0x26, 1, 0xee]);
        let packet = [
            long(&[0x46, 1, 0x50]),
            long(&vps),
            short(&sps),
            long(&pps),
            slice.clone(),
        ]
        .concat();
        let headers = hevc_headers(&packet).unwrap();
        assert_eq!(headers, [long(&vps), long(&sps), long(&pps)].concat());
        assert_eq!(
            hevc_headers(&[long(&vps), long(&sps), slice].concat()),
            None
        );

        let mut par = AVCodecParameters::new();
        set_headers(&mut par, &[9; 40]).unwrap();
        set_headers(&mut par, &headers).unwrap();
        // SAFETY: `set_headers` wrote `extradata_size` bytes at `extradata`.
        #[allow(unsafe_code)]
        let held = unsafe {
            std::slice::from_raw_parts(par.extradata, usize::try_from(par.extradata_size).unwrap())
        };
        assert_eq!(held, headers);
    }
}
