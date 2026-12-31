use super::backend::Decoder;
use super::scaler::Scalers;
use super::{hw, VideoDecoder};
use crate::MediaError;
use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use std::sync::{Mutex, PoisonError};

type Kind = (Decoder, ffi::AVCodecID, ffi::AVPixelFormat);

static VERDICTS: Mutex<Vec<(Kind, bool)>> = Mutex::new(Vec::new());

fn verdict(kind: Kind) -> Option<bool> {
    let list = VERDICTS.lock().unwrap_or_else(PoisonError::into_inner);
    list.iter().find(|(k, _)| *k == kind).map(|(_, good)| *good)
}

fn judge(kind: Kind, good: bool) {
    let mut list = VERDICTS.lock().unwrap_or_else(PoisonError::into_inner);
    match list.iter_mut().find(|(k, _)| *k == kind) {
        Some(entry) => entry.1 &= good,
        None => list.push((kind, good)),
    }
}

pub(super) fn refused(backend: Decoder, codec: ffi::AVCodecID, format: ffi::AVPixelFormat) -> bool {
    verdict((backend, codec, format)) == Some(false)
}

impl VideoDecoder {
    pub(super) fn check_once(&self, n: usize, frame: &AVFrame) -> Result<(), MediaError> {
        let kind = (self.backend, self.decoder.codec_id, self.decoder.sw_pix_fmt);
        let trusted = kind.0 == Decoder::Direct3d11 && kind.1 != ffi::AV_CODEC_ID_AV1;
        let agrees = match verdict(kind) {
            _ if trusted => return Ok(()),
            Some(known) => known,
            None => {
                let keyframe = self.index.entries.get(n).is_some_and(|e| e.keyframe);
                let theirs = keyframe
                    .then(|| self.in_software(n))
                    .flatten()
                    .map(|theirs| same_samples(frame, &theirs));
                let Some(agrees) = theirs else {
                    return Ok(());
                };
                judge(kind, agrees);
                agrees
            }
        };
        if agrees {
            Ok(())
        } else {
            Err(MediaError::Ffmpeg(
                "hardware frame differs from software".into(),
            ))
        }
    }

    fn in_software(&self, n: usize) -> Option<AVFrame> {
        let (mut software, _) = Self::open_reader(
            self.src.clone(),
            self.index.clone(),
            Decoder::Software,
            None,
            None,
            true,
        )
        .ok()?;
        software.decode_exact(n).ok()
    }
}

fn same_samples(a: &AVFrame, b: &AVFrame) -> bool {
    let planar = (a.format != b.format)
        .then(|| Scalers::default().repack(a, b.format).ok())
        .flatten();
    let a = planar.as_ref().unwrap_or(a);
    if (a.format, a.width, a.height) != (b.format, b.width, b.height) {
        return false;
    }
    let (Some(x), Some(y)) = (hw::flat(a), hw::flat(b)) else {
        return false;
    };
    // SAFETY: the format is one a decoded frame holds, and libavutil's
    // description of it lives for the whole run.
    #[allow(unsafe_code)]
    let desc = unsafe { ffi::av_pix_fmt_desc_get(a.format).as_ref() };
    let words = desc.is_some_and(|d| {
        d.nb_components > 0
            && d.flags & ffi::AV_PIX_FMT_FLAG_BE as u64 == 0
            && d.comp[..usize::from(d.nb_components)]
                .iter()
                .all(|c| c.step == 2 && (9..=16).contains(&c.depth))
    });
    if words {
        let sample = |s: &[u8]| u16::from_le_bytes([s[0], s[1]]);
        x.chunks_exact(2)
            .zip(y.chunks_exact(2))
            .all(|(p, q)| sample(p).abs_diff(sample(q)) <= 1)
    } else {
        x.iter().zip(&y).all(|(p, q)| p.abs_diff(*q) <= 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decoder_that_gave_a_wrong_frame_is_not_offered_that_kind_again() {
        let codec = ffi::AV_CODEC_ID_AV1;
        let (wrong, right) = (ffi::AV_PIX_FMT_YUV444P12LE, ffi::AV_PIX_FMT_YUV444P10LE);
        assert!(!refused(Decoder::Vaapi, codec, wrong));
        judge((Decoder::Vaapi, codec, wrong), false);
        judge((Decoder::Vaapi, codec, wrong), true);
        judge((Decoder::Vaapi, codec, right), true);
        assert!(refused(Decoder::Vaapi, codec, wrong));
        assert!(!refused(Decoder::Vaapi, codec, right));
        assert!(!refused(Decoder::Nvdec, codec, wrong));
    }

    #[test]
    fn one_step_apart_is_the_same_picture_at_any_depth() -> Result<(), Box<dyn std::error::Error>> {
        let ten = |sample: u16| -> Result<AVFrame, rsmpeg::error::RsmpegError> {
            let mut frame = AVFrame::new();
            frame.set_format(ffi::AV_PIX_FMT_GRAY10LE);
            frame.set_width(16);
            frame.set_height(16);
            frame.alloc_buffer()?;
            let stride = usize::try_from(frame.linesize[0]).unwrap_or(0);
            // SAFETY: the plane was just allocated with 16 rows of `stride`.
            #[allow(unsafe_code)]
            let plane = unsafe { std::slice::from_raw_parts_mut(frame.data[0], stride * 16) };
            for word in plane.chunks_exact_mut(2) {
                word.copy_from_slice(&sample.to_le_bytes());
            }
            Ok(frame)
        };
        let low = ten(0x00ff)?;
        assert!(same_samples(&low, &ten(0x0100)?));
        assert!(!same_samples(&low, &ten(0x0101)?));
        Ok(())
    }
}
