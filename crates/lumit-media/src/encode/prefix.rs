use super::*;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avformat::AVFormatContextInput;

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    encoder: String,
    width: i32,
    height: i32,
    rate: (i32, i32),
    delay: i32,
    header: Vec<u8>,
}

impl Encoder {
    #[must_use]
    pub fn prefix_settings(&self) -> Option<Settings> {
        let v = self.video.as_ref()?;
        let ctx = &v.ctx;
        let written = self.output.streams().first()?.codecpar();
        let size = usize::try_from(ctx.extradata_size).ok()?;
        let header = if size == 0 {
            Vec::new()
        } else {
            if ctx.extradata.is_null() || size > 1 << 20 {
                return None;
            }
            #[allow(unsafe_code)]
            unsafe {
                std::slice::from_raw_parts(ctx.extradata, size).to_vec()
            }
        };
        Some(Settings {
            encoder: v.encoder.to_owned(),
            width: written.width,
            height: written.height,
            rate: (ctx.time_base.num, ctx.time_base.den),
            delay: ctx.has_b_frames,
            header,
        })
    }

    pub fn leave(&mut self) {
        if self.closed {
            return;
        }
        if let Some(v) = self.video.as_mut() {
            let _ = v.ctx.send_frame(None);
            let _ = drain_packets(&mut v.ctx, &mut self.output, 0, true);
        }
        #[allow(unsafe_code)]
        unsafe {
            ffi::av_interleaved_write_frame(self.output.as_mut_ptr(), std::ptr::null_mut());
            ffi::av_write_frame(self.output.as_mut_ptr(), std::ptr::null_mut());
        }
        self.finished = true;
    }
}

pub struct Prefix {
    input: AVFormatContextInput,
    base: AVRational,
    origin: Option<i64>,
    decoded: i64,
    annex_b: bool,
}

impl Prefix {
    pub fn open(path: &Path, settings: &Settings) -> Result<Self, MediaError> {
        let name = CString::new(path.to_str().ok_or(MediaError::BadPath)?)
            .map_err(|_| MediaError::BadPath)?;
        let input = AVFormatContextInput::open(&name)?;
        let (base, delay) = {
            let streams = input.streams();
            let video = streams
                .first()
                .ok_or_else(|| MediaError::Ffmpeg("missing video stream".into()))?;
            let params = video.codecpar();
            if params.codec_type != ffi::AVMEDIA_TYPE_VIDEO
                || params.width != settings.width
                || params.height != settings.height
            {
                return Err(MediaError::Ffmpeg("video settings changed".into()));
            }
            (video.time_base, settings.delay.max(params.video_delay))
        };
        let annex_b =
            settings.header.starts_with(&[0, 0, 0, 1]) || settings.header.starts_with(&[0, 0, 1]);
        Ok(Self {
            input,
            base,
            origin: None,
            decoded: -i64::from(delay),
            annex_b,
        })
    }

    fn next(&mut self, clock: AVRational) -> Result<Option<AVPacket>, MediaError> {
        while let Some(mut packet) = self.input.read_packet()? {
            if packet.stream_index != 0 {
                continue;
            }
            if packet.pts == ffi::AV_NOPTS_VALUE
                || packet.flags & ffi::AV_PKT_FLAG_CORRUPT as i32 != 0
            {
                return Err(MediaError::Ffmpeg("invalid video checkpoint".into()));
            }
            let start = *self.origin.get_or_insert(packet.pts);
            let pts = packet.pts.saturating_sub(start);
            packet.set_pts(pts);
            if packet.dts != ffi::AV_NOPTS_VALUE {
                let dts = packet.dts.saturating_sub(start);
                packet.set_dts(dts);
            }
            packet.rescale_ts(self.base, clock);
            if packet.dts == ffi::AV_NOPTS_VALUE {
                packet.set_dts(self.decoded);
            }
            self.decoded += 1;
            return Ok(Some(packet));
        }
        Ok(None)
    }

    pub fn checkpoints(
        mut self,
        settings: &Settings,
        limit: usize,
        stop: &dyn Fn() -> bool,
    ) -> Vec<usize> {
        let mut points = Vec::new();
        let clock = AVRational {
            num: settings.rate.0,
            den: settings.rate.1,
        };
        let mut pending = std::collections::BTreeSet::new();
        let mut through = 0usize;
        for index in 0..=limit {
            if stop() {
                break;
            }
            let Ok(Some(p)) = self.next(clock) else {
                break;
            };
            let Ok(n) = usize::try_from(p.pts) else {
                break;
            };
            let key = p.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0;
            if index == 0 && !key {
                break;
            }
            if key && n == index && through == index && index > 0 {
                points.push(index);
            }
            if n < through || !pending.insert(n) || pending.len() > 256 {
                break;
            }
            while pending.remove(&through) {
                through += 1;
            }
            if n >= limit {
                break;
            }
        }
        points
    }

    pub fn copy_one(&mut self, encoder: &mut Encoder) -> Result<(), MediaError> {
        let v = encoder
            .video
            .as_mut()
            .ok_or_else(|| MediaError::Ffmpeg("missing video encoder".into()))?;
        let mut p = self
            .next(v.ctx.time_base)?
            .ok_or_else(|| MediaError::Ffmpeg("incomplete video checkpoint".into()))?;
        if self.annex_b
            && matches!(
                v.ctx.codec_id,
                ffi::AV_CODEC_ID_H264 | ffi::AV_CODEC_ID_HEVC
            )
        {
            annex_b(&mut p)?;
        }
        p.set_duration(1);
        p.set_pos(-1);
        let to = encoder
            .output
            .streams()
            .first()
            .ok_or_else(|| MediaError::Ffmpeg("output stream missing".into()))?
            .time_base;
        p.rescale_ts(v.ctx.time_base, to);
        encoder
            .output
            .interleaved_write_frame(&mut p)
            .map_err(at("copying exported video"))?;
        v.next_pts += 1;
        Ok(())
    }
}

fn annex_b(p: &mut AVPacket) -> Result<(), MediaError> {
    let fail = || MediaError::Ffmpeg("invalid video packet".into());
    #[allow(unsafe_code)]
    let bytes = unsafe {
        if ffi::av_packet_make_writable(p.as_mut_ptr()) < 0 || p.size <= 0 || p.data.is_null() {
            return Err(fail());
        }
        std::slice::from_raw_parts_mut(p.data, p.size as usize)
    };
    let mut at = 0;
    while at < bytes.len() {
        let length = bytes.get_mut(at..at + 4).ok_or_else(fail)?;
        let n = u32::from_be_bytes((*length).try_into().map_err(|_| fail())?) as usize;
        if n == 0 || n > bytes.len() - at - 4 {
            return Err(fail());
        }
        bytes[at..at + 4].copy_from_slice(&[0, 0, 0, 1]);
        at += 4 + n;
    }
    Ok(())
}
