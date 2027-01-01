use super::*;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avcodec::{AVCodecParserContext, AVPacket};

impl VideoCodec {
    pub fn in_this_build(self) -> bool {
        encoder_candidates(self).iter().any(|name| {
            CString::new(*name).is_ok_and(|name| AVCodec::find_encoder_by_name(&name).is_some())
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn build_video_ctx(
    name: &str,
    v: &VideoSettings,
    global_header: bool,
) -> Result<AVCodecContext, MediaError> {
    video_context(name, v, global_header, None)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn video_context(
    name: &str,
    v: &VideoSettings,
    global_header: bool,
    frames: Option<&rsmpeg::avutil::AVBufferRef>,
) -> Result<AVCodecContext, MediaError> {
    let cname = CString::new(name).map_err(|_| MediaError::BadPath)?;
    let codec = AVCodec::find_encoder_by_name(&cname)
        .ok_or_else(|| MediaError::Ffmpeg(format!("encoder {name} not in this FFmpeg build")))?;
    let mut ctx = AVCodecContext::new(&codec);
    let (width, height) = v.coded_size();
    let width =
        i32::try_from(width).map_err(|_| MediaError::Ffmpeg("frame width overflows".into()))?;
    let height =
        i32::try_from(height).map_err(|_| MediaError::Ffmpeg("frame height overflows".into()))?;
    ctx.set_width(width);
    ctx.set_height(height);
    let clock = AVRational {
        num: v.fps_den,
        den: v.fps_num,
    };
    ctx.set_time_base(clock);
    ctx.set_framerate(AVRational {
        num: v.fps_num,
        den: v.fps_den,
    });
    if let Some(frames) = frames {
        ctx.set_pix_fmt(ffi::AV_PIX_FMT_VULKAN);
        // FFmpeg takes ownership of this additional reference on the context.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).hw_frames_ctx = ffi::av_buffer_ref(frames.as_ptr());
            if ctx.hw_frames_ctx.is_null() {
                return Err(MediaError::Ffmpeg(
                    "Vulkan encoder frame pool allocation failed".into(),
                ));
            }
        }
    } else {
        ctx.set_pix_fmt(pix_fmt_for(v.codec, name, v.depth));
    }
    if name.ends_with("_vaapi") {
        crate::vaapi::attach(&mut ctx, width, height)?;
    }
    ctx.set_gop_size(30);
    if name == "libx265" {
        set_private_option(&mut ctx, c"x265-params", c"open-gop=0");
    }
    let software_av1 = name == "libsvtav1";
    if software_av1 {
        set_private_option(&mut ctx, c"preset", c"7");
        ctx.set_flags(ctx.flags | ffi::AV_CODEC_FLAG_CLOSED_GOP as i32);
    }
    let sized = !software_av1 || width.min(height) >= 64;
    let bit_rate = v.bit_rate.filter(|_| sized);
    if let Some(rate) = bit_rate {
        ctx.set_bit_rate(rate);
    }
    if global_header {
        // mp4 wants codec parameters up front, not repeated in-band.
        ctx.set_flags(ctx.flags | ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
    }
    // H.264 high profile (docs/06 §7.5) and the VBR peak. These are plain
    // context fields rsmpeg has no safe setter for yet; written directly
    // rather than through an options dictionary because rsmpeg's
    // `open(Some(dict))` error path double-frees the dictionary when a
    // hardware encoder refuses to open — exactly the case the ladder must
    // survive.
    let profile = (v.codec == VideoCodec::H264).then_some(ffi::AV_PROFILE_H264_HIGH as i32);
    // Constant bitrate: the floor and the ceiling are the target itself.
    let cbr = bit_rate.filter(|_| v.cbr);
    let peak = v.max_rate.filter(|_| !software_av1);
    set_rate_and_profile(&mut ctx, profile, cbr.or(peak));
    if let Some(rate) = cbr {
        // SAFETY: as in `set_rate_and_profile`: the context is ours and not
        // yet open, and `rc_min_rate` is a plain field `avcodec_open2` reads.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).rc_min_rate = rate;
        }
        // Each encoder's own word for it. libvpx and Quick Sync read a floor
        // equal to the ceiling as CBR already, and x265 holds to its buffer.
        match name {
            "libx264" => set_private_option(&mut ctx, c"nal-hrd", c"cbr"),
            "h264_vulkan" | "hevc_vulkan" => set_private_option(&mut ctx, c"rc_mode", c"cbr"),
            "libsvtav1" => set_private_option(&mut ctx, c"svtav1-params", c"pred-struct=1"),
            n if n.ends_with("_nvenc") || n.ends_with("_amf") => {
                set_private_option(&mut ctx, c"rc", c"cbr");
            }
            _ => {}
        }
    }
    if v.codec == VideoCodec::Vp9 {
        // A sensible speed for a delivery file, every core in use, and with
        // no bitrate asked for, constant quality rather than libvpx's own
        // starved default.
        set_private_option(&mut ctx, c"deadline", c"good");
        set_private_option(&mut ctx, c"cpu-used", c"4");
        set_private_option(&mut ctx, c"row-mt", c"1");
        // SAFETY: a plain field of a context that is ours and not yet open.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).thread_count = 0;
        }
        if v.bit_rate.is_none() {
            set_private_option(&mut ctx, c"crf", c"31");
            ctx.set_bit_rate(0);
        }
    }
    set_colour_tags(&mut ctx, v.colour, Some(v.codec));
    v.set_extra(&mut ctx);
    if let Some(p) = v.codec.prores_profile() {
        // SAFETY: the context is ours and not yet open, `priv_data` is the
        // prores_ks options block `AVCodecContext::new` allocated, and the
        // name is a NUL-terminated literal. Both are plain option writes.
        #[allow(unsafe_code)]
        unsafe {
            let raw = ctx.as_mut_ptr();
            ffi::av_opt_set_int((*raw).priv_data, c"profile".as_ptr(), p, 0);
            // libavcodec runs one thread unless told; ProRes splits well.
            (*raw).thread_count = 0;
        }
    }
    if let Some(format) = v.codec.hap_format() {
        set_private_option(&mut ctx, c"format", format);
        set_private_option(&mut ctx, c"chunks", v.hap_chunks());
        // SAFETY: a plain field of a context that is ours and not yet open.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).thread_count = 0;
        }
    }
    ctx.open(None)?;
    ctx.set_time_base(clock);
    // Some VAAPI drivers can't write the stream header an mp4 needs up
    // front, and many players won't open the file without it.
    if global_header && name.ends_with("_vaapi") && ctx.extradata_size == 0 {
        return Err(MediaError::Ffmpeg(
            "the VAAPI driver gave no stream header".into(),
        ));
    }
    Ok(ctx)
}

/// Prove an encoder actually works at the export's exact size and rate by
/// encoding 16 blank frames (docs/impl/media-io.md §7: hardware encoders
/// fail late and weirdly — a build can carry NVENC on a machine with no
/// NVIDIA driver, or the driver can be out of sessions). Errors mean "next
/// rung, please", never a failed export.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn test_encode(name: &str, v: &VideoSettings) -> Result<Option<Vec<u8>>, MediaError> {
    let mut headers = None;
    let mut first = Vec::new();
    let mut keep = |packet: &[u8]| {
        if name == "hevc_vaapi" && headers.is_none() {
            headers = crate::vaapi::hevc_headers(packet);
        }
        if v.codec == VideoCodec::Av1 && first.is_empty() {
            first = packet.to_vec();
        }
    };
    let mut ctx = build_video_ctx(name, v, false)?;
    let (width, height) = v.coded_size();
    let blank = blank_frame(pix_fmt_for(v.codec, name, v.depth), width, height)?;
    for n in 0..16 {
        let mut frame = crate::vaapi::to_device(&mut ctx, blank.clone())?;
        frame.set_pts(n);
        ctx.send_frame(Some(&frame))?;
        read_packets(&mut ctx, false, &mut keep)?;
    }
    ctx.send_frame(None)?;
    read_packets(&mut ctx, true, &mut keep)?;
    if v.codec == VideoCodec::Av1 {
        let written = av1_size(first)?;
        if written != (width, height) {
            return Err(MediaError::Ffmpeg(format!(
                "it writes {}x{} for {width}x{height}",
                written.0, written.1
            )));
        }
    }
    Ok(headers)
}

#[cfg(not(target_arch = "wasm32"))]
fn av1_size(mut packet: Vec<u8>) -> Result<(u32, u32), MediaError> {
    let failed = || MediaError::Ffmpeg("its AV1 could not be read".into());
    let len = packet.len();
    packet.resize(len + ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize, 0);
    let codec = AVCodec::find_decoder(ffi::AV_CODEC_ID_AV1).ok_or_else(failed)?;
    let mut ctx = AVCodecContext::new(&codec);
    let mut parser = AVCodecParserContext::init(ffi::AV_CODEC_ID_AV1).ok_or_else(failed)?;
    parser.parse_packet(
        &mut ctx,
        &mut AVPacket::new(),
        packet.get(..len).ok_or_else(failed)?,
    )?;
    let side = |n: i32| u32::try_from(n).map_err(|_| failed());
    Ok((side(parser.width)?, side(parser.height)?))
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn discard_packets(ctx: &mut AVCodecContext, at_eof: bool) -> Result<(), MediaError> {
    read_packets(ctx, at_eof, &mut |_| {})
}

fn read_packets(
    ctx: &mut AVCodecContext,
    at_eof: bool,
    seen: &mut impl FnMut(&[u8]),
) -> Result<(), MediaError> {
    loop {
        match ctx.receive_packet() {
            Ok(packet) => {
                if let (false, Ok(len)) = (packet.data.is_null(), usize::try_from(packet.size)) {
                    // SAFETY: the packet owns `size` readable bytes at `data`.
                    #[allow(unsafe_code)]
                    seen(unsafe { std::slice::from_raw_parts(packet.data, len) });
                }
            }
            Err(rsmpeg::error::RsmpegError::EncoderDrainError) if !at_eof => return Ok(()),
            Err(rsmpeg::error::RsmpegError::EncoderDrainError)
            | Err(rsmpeg::error::RsmpegError::EncoderFlushedError) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
}

/// One of the encoder's own options, by name, before it opens. An encoder
/// without it leaves it unread, which is the answer wanted: the option is
/// a refinement, never what makes the file.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn set_private_option(
    ctx: &mut AVCodecContext,
    key: &std::ffi::CStr,
    value: &std::ffi::CStr,
) {
    // SAFETY: the context is ours and not yet open, `priv_data` is the
    // options block `AVCodecContext::new` allocated for this encoder, and both
    // strings are NUL-terminated and alive for the call, which copies them.
    #[allow(unsafe_code)]
    unsafe {
        let raw = ctx.as_mut_ptr();
        if !(*raw).priv_data.is_null() {
            ffi::av_opt_set((*raw).priv_data, key.as_ptr(), value.as_ptr(), 0);
        }
    }
}

/// Write the profile and VBR-peak fields rsmpeg's safe setters do not cover:
/// one audited raw-struct touch, before `open`, on a context we exclusively
/// own — the same discipline as the plane helpers below.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn set_rate_and_profile(
    ctx: &mut AVCodecContext,
    profile: Option<i32>,
    max_rate: Option<i64>,
) {
    // SAFETY: `as_mut_ptr` yields the context this wrapper exclusively owns
    // (no FFmpeg call is running concurrently), and `profile`,
    // `rc_max_rate`, `rc_buffer_size` are plain integer fields that
    // `avcodec_open2` reads later.
    #[allow(unsafe_code)]
    unsafe {
        let raw = ctx.as_mut_ptr();
        if let Some(p) = profile {
            (*raw).profile = p;
        }
        if let Some(peak) = max_rate {
            (*raw).rc_max_rate = peak;
            // Decoder buffer: two seconds' worth of peak is the customary
            // VBV window; clamped because the field is 32-bit.
            (*raw).rc_buffer_size =
                i32::try_from(peak.saturating_mul(2).min(i64::from(i32::MAX))).unwrap_or(i32::MAX);
        }
    }
}
