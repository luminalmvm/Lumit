#[cfg(not(target_arch = "wasm32"))]
use super::context::set_private_option;
use super::VideoCodec;
#[cfg(not(target_arch = "wasm32"))]
use super::{ffi, AVCodecContext, AVRational, ColourTags, VideoSettings};
#[cfg(not(target_arch = "wasm32"))]
use crate::MediaError;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avcodec::AVCodecParameters;
#[cfg(not(target_arch = "wasm32"))]
use std::ffi::CStr;

#[cfg(not(target_arch = "wasm32"))]
const DNXHR_LEAST: (u32, u32) = (256, 120);
#[cfg(not(target_arch = "wasm32"))]
const MPEG2_RATES: [(i32, i32); 8] = [
    (24_000, 1001),
    (24, 1),
    (25, 1),
    (30_000, 1001),
    (30, 1),
    (50, 1),
    (60_000, 1001),
    (60, 1),
];

impl VideoCodec {
    #[cfg(not(target_arch = "wasm32"))]
    fn dnxhr_profile(self) -> Option<&'static CStr> {
        match self {
            VideoCodec::DnxhrLb => Some(c"dnxhr_lb"),
            VideoCodec::DnxhrSq => Some(c"dnxhr_sq"),
            VideoCodec::DnxhrHq => Some(c"dnxhr_hq"),
            VideoCodec::DnxhrHqx => Some(c"dnxhr_hqx"),
            VideoCodec::Dnxhr444 => Some(c"dnxhr_444"),
            _ => None,
        }
    }

    pub fn rgb(self) -> bool {
        matches!(
            self,
            VideoCodec::CineForm
                | VideoCodec::Ffv1
                | VideoCodec::UtVideo
                | VideoCodec::MagicYuv
                | VideoCodec::Jpeg2000
        )
    }

    pub fn deep(self) -> bool {
        self.is_prores()
            || matches!(
                self,
                VideoCodec::DnxhrHqx
                    | VideoCodec::Dnxhr444
                    | VideoCodec::CineForm
                    | VideoCodec::Ffv1
                    | VideoCodec::Jpeg2000
            )
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ColourTags {
    pub(super) fn matrix_and_range(
        self,
        codec: Option<VideoCodec>,
    ) -> (ffi::AVColorSpace, ffi::AVColorRange) {
        match codec {
            Some(VideoCodec::MotionJpeg) => (ffi::AVCOL_SPC_BT470BG, ffi::AVCOL_RANGE_JPEG),
            Some(c) if c.rgb() => (ffi::AVCOL_SPC_RGB, ffi::AVCOL_RANGE_JPEG),
            _ => (self.av().2, ffi::AVCOL_RANGE_MPEG),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl VideoSettings {
    pub(super) fn large_enough(&self) -> Result<(), MediaError> {
        let (w, h) = DNXHR_LEAST;
        if self.codec.dnxhr_profile().is_some() && (self.width < w || self.height < h) {
            return Err(MediaError::Ffmpeg(format!("DNxHR starts at {w} × {h}")));
        }
        Ok(())
    }

    pub(super) fn set_extra(&self, ctx: &mut AVCodecContext) {
        let codec = self.codec;
        if let Some(profile) = codec.dnxhr_profile() {
            set_private_option(ctx, c"profile", profile);
        }
        let mpeg2 = codec == VideoCodec::Mpeg2;
        if codec.dnxhr_profile().is_none()
            && !codec.rgb()
            && !mpeg2
            && codec != VideoCodec::MotionJpeg
        {
            return;
        }
        // SAFETY: plain fields of a context that is ours and not yet open.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).thread_count = 0;
            if codec == VideoCodec::Ffv1 {
                (*ctx.as_mut_ptr()).level = 3;
            }
        }
        if codec == VideoCodec::Ffv1 {
            ctx.set_gop_size(1);
        }
        if codec == VideoCodec::Jpeg2000 {
            set_private_option(ctx, c"pred", c"dwt53");
        }
        if mpeg2 {
            ctx.set_gop_size(15);
            let rate = mpeg2_rate(self.fps_num, self.fps_den);
            ctx.set_framerate(rate);
            ctx.set_time_base(AVRational {
                num: rate.den,
                den: rate.num,
            });
        }
        if codec == VideoCodec::MotionJpeg || mpeg2 && self.bit_rate.is_none() {
            ctx.set_flags(ctx.flags | ffi::AV_CODEC_FLAG_QSCALE as i32);
            // SAFETY: as above.
            #[allow(unsafe_code)]
            unsafe {
                (*ctx.as_mut_ptr()).global_quality = 2 * ffi::FF_QP2LAMBDA as i32;
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn mpeg2_rate(num: i32, den: i32) -> AVRational {
    let wanted = f64::from(num) / f64::from(den.max(1));
    let mut best = (f64::INFINITY, AVRational { num: 25, den: 1 });
    for (base, over) in MPEG2_RATES {
        for times in 1..=4 {
            for by in 1..=32 {
                let (num, den) = (base * times, over * by);
                let off = (f64::from(num) / f64::from(den) - wanted).abs();
                if off < best.0 {
                    best = (off, AVRational { num, den });
                }
            }
        }
    }
    best.1
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn crop_right(par: &mut AVCodecParameters, columns: i32) -> Result<(), MediaError> {
    // SAFETY: the parameters are ours alone. FFmpeg allocates the sixteen bytes
    // and frees them with the parameters.
    #[allow(unsafe_code)]
    let crop = unsafe {
        let raw = par.as_mut_ptr();
        let side = ffi::av_packet_side_data_new(
            &mut (*raw).coded_side_data,
            &mut (*raw).nb_coded_side_data,
            ffi::AV_PKT_DATA_FRAME_CROPPING,
            16,
            0,
        );
        if side.is_null() || (*side).data.is_null() {
            return Err(MediaError::Ffmpeg("no room for the crop".into()));
        }
        std::slice::from_raw_parts_mut((*side).data, 16)
    };
    crop.fill(0);
    crop[12..].copy_from_slice(&columns.to_le_bytes());
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
