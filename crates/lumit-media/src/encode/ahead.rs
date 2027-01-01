use std::ffi::CString;
use std::path::Path;
use std::thread::JoinHandle;

use rsmpeg::avcodec::AVCodecContext;
use rsmpeg::ffi;

use super::{pick_encoder, VideoSettings};

pub(super) type Picked = (AVCodecContext, &'static str, Option<Vec<u8>>);

pub struct Ahead {
    pub(super) video: VideoSettings,
    pub(super) global_header: bool,
    pub(super) picking: Option<JoinHandle<Option<Picked>>>,
}

impl Ahead {
    pub fn start(path: &Path, video: VideoSettings) -> Option<Self> {
        let global_header = wants_global_header(path)?;
        let asked = video.clone();
        let picking = std::thread::Builder::new()
            .name("lumit-encoder".into())
            .spawn(move || pick_encoder(&asked, global_header))
            .ok()?;
        Some(Self {
            video,
            global_header,
            picking: Some(picking),
        })
    }

    pub(super) fn take(mut self, video: &VideoSettings, global_header: bool) -> Option<Picked> {
        let same = self.video == *video && self.global_header == global_header;
        let picked = self.picking.take()?.join().ok()?;
        picked.filter(|_| same)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        if let Some(picking) = self.picking.take() {
            let _ = picking.join();
        }
    }
}

fn wants_global_header(path: &Path) -> Option<bool> {
    let name = CString::new(path.to_str()?).ok()?;
    // SAFETY: the name is a NUL-terminated string alive for the call, the two
    // others may be null, and what comes back is null or one of FFmpeg's own
    // static descriptions, only read here.
    #[allow(unsafe_code)]
    let flags = unsafe {
        ffi::av_guess_format(std::ptr::null(), name.as_ptr(), std::ptr::null())
            .as_ref()?
            .flags
    };
    Some(flags & ffi::AVFMT_GLOBALHEADER as i32 != 0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::encode::{BitDepth, Encoder, Metadata, VideoCodec};

    fn settings(width: u32) -> VideoSettings {
        VideoSettings {
            codec: VideoCodec::H264,
            width,
            height: 256,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: Default::default(),
            depth: BitDepth::Eight,
        }
    }

    fn written(path: &Path, ahead: Option<Ahead>) -> Vec<u8> {
        let video = settings(256);
        let mut encoder =
            Encoder::open_picked(path, &video, ahead, None, &[], &Metadata::new()).unwrap();
        for n in 0..8u8 {
            encoder.write_rgba(&[n * 20; 256 * 256 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        drop(encoder);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn an_encoder_picked_ahead_writes_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.mp4", "a.avi"] {
            let path = dir.path().join(name);
            let plain = written(&path, None);
            let picked = Ahead::start(&path, settings(256));
            assert!(picked.is_some());
            assert!(plain == written(&path, picked), "{name}");
        }
    }

    #[test]
    fn one_picked_for_another_size_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let plain = written(&path, None);
        assert!(plain == written(&path, Ahead::start(&path, settings(512))));
    }
}
