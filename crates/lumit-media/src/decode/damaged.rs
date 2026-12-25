use super::VideoDecoder;
use crate::MediaError;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avutil::AVFrame;
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi;
use std::path::PathBuf;

const KEYFRAME_TRIES: usize = 8;
const LOST_IN_A_ROW: usize = 64;

#[derive(Default)]
pub(super) struct Damage {
    lost: usize,
    in_a_row: usize,
    unsound: Vec<usize>,
    ahead: Option<AVFrame>,
    ended: bool,
    pub(super) stood_in: bool,
}

impl Damage {
    pub(super) fn sought(&mut self) {
        self.lost = 0;
        self.in_a_row = 0;
        self.ahead = None;
        self.ended = false;
    }
}

pub(super) struct Walk {
    sought: bool,
    landing: bool,
    pub(super) dropped: bool,
    pub(super) before: Option<AVFrame>,
}

impl Walk {
    pub(super) fn new(sought: bool) -> Self {
        Self {
            sought,
            landing: sought,
            dropped: false,
            before: None,
        }
    }
}

impl VideoDecoder {
    pub(super) fn decode_exact_once(&mut self, n: usize) -> Result<AVFrame, MediaError> {
        self.decode_exact_until(n, || false)
    }

    pub(super) fn decode_exact_until(&mut self, n: usize, interrupted: impl Fn() -> bool) -> Result<AVFrame, MediaError> {
        for _ in 0..KEYFRAME_TRIES {
            if interrupted() { return Err(MediaError::Interrupted); }
            if let Some(frame) = self.walk_to(n, &interrupted)? {
                return Ok(frame);
            }
        }
        Err(MediaError::Ffmpeg(format!("nothing reads near frame {n}")))
    }

    pub(super) fn sound_keyframe(&self, n: usize) -> usize {
        let mut key = self.index.nearest_keyframe_at_or_before(n);
        while key > 0 && self.damage.unsound.contains(&key) {
            key = self.index.nearest_keyframe_at_or_before(key - 1);
        }
        key
    }

    pub(super) fn missed_keyframe(&mut self, key: usize, walk: &mut Walk, pts: i64) -> bool {
        std::mem::take(&mut walk.landing)
            && self.damage.lost > 0
            && self.index.pts_of_frame(key).is_some_and(|at| pts > at)
            && self.distrust(key)
    }

    fn distrust(&mut self, key: usize) -> bool {
        if self.damage.unsound.contains(&key) {
            return false;
        }
        self.damage.unsound.push(key);
        self.next_sequential = None;
        key > 0
    }

    pub(super) fn past_damage(
        &mut self,
        n: usize,
        key: usize,
        walk: Walk,
        next: Result<(i64, AVFrame), MediaError>,
    ) -> Result<Option<AVFrame>, MediaError> {
        self.next_sequential = None;
        let want = self.index.pts_of_frame(n).unwrap_or_default();
        let overshot = walk.dropped || next.is_ok() || self.damage.ended;
        if walk.sought && walk.before.is_none() && overshot && self.distrust(key) {
            return Ok(None);
        }
        if self.damage.lost == 0 {
            return Err(match next {
                Ok((got, _)) => {
                    MediaError::Ffmpeg(format!("seek overshot: wanted pts {want}, got {got}"))
                }
                Err(e) => e,
            });
        }
        if walk.sought && walk.before.is_none() && self.distrust(key) {
            return Ok(None);
        }
        let held = self.last.take().filter(|_| !walk.sought);
        let near = walk.before.or(held.map(|(_, frame)| frame));
        let next = next.map(|(_, frame)| frame);
        let frame = match (&near, &next) {
            (Some(frame), _) | (None, Ok(frame)) => frame.clone(),
            (None, Err(_)) => return next.map(Some),
        };
        if let (Ok(next), false) = (next, walk.dropped) {
            self.damage.ahead = Some(next);
            self.next_sequential = Some(n + 1);
        }
        self.last = Some((want, frame.clone()));
        self.damage.stood_in = true;
        Ok(Some(frame))
    }

    pub(super) fn note_lost(&self, n: usize) {
        let path = &self.src.path;
        crate::sequence::note_frame(
            path,
            || PathBuf::from(format!("{} (frame {n})", path.display())),
            self.damage.stood_in,
        );
    }

    pub(super) fn next_decoded_frame(&mut self, want_pts: i64, interrupted: &impl Fn() -> bool) -> Result<AVFrame, MediaError> {
        if let Some(frame) = self.damage.ahead.take() {
            return Ok(frame);
        }
        loop {
            match self.decoder.receive_frame() {
                Ok(frame) => {
                    self.damage.in_a_row = 0;
                    return Ok(frame);
                }
                Err(RsmpegError::DecoderDrainError | RsmpegError::DecoderFlushedError) => {}
                Err(e) => {
                    self.carry_on(e)?;
                    continue;
                }
            }
            if interrupted() {
                self.next_sequential = None;
                return Err(MediaError::Interrupted);
            }
            let packet = self.next_packet()?;
            if self.skip_nonref_preroll {
                use rsmpeg::UnsafeDerefMut;
                let skip = packet.as_ref().is_some_and(|p| p.pts != ffi::AV_NOPTS_VALUE && p.pts < want_pts);
                #[allow(unsafe_code)]
                unsafe {
                    self.decoder.deref_mut().skip_frame = if skip {
                        ffi::AVDISCARD_NONREF
                    } else {
                        ffi::AVDISCARD_DEFAULT
                    };
                }
            }
            if let Err(e) = self.decoder.send_packet(packet.as_ref()) {
                self.carry_on(e)?;
            } else if let Some(packet) = packet {
                self.retain_reference_packet(packet);
            }
        }
    }

    fn next_packet(&mut self) -> Result<Option<AVPacket>, MediaError> {
        loop {
            match self.input.read_packet()? {
                Some(packet) if packet.stream_index != self.stream_index => {}
                packet => return Ok(packet),
            }
        }
    }

    fn carry_on(&mut self, e: RsmpegError) -> Result<(), MediaError> {
        self.damage.ended = matches!(e, RsmpegError::DecoderFlushedError);
        let over = self.damage.ended || e.raw_error() == Some(ffi::AVERROR(ffi::ENOMEM));
        self.damage.in_a_row += 1;
        if over
            || self.run.is_some()
            || !self.decoder.hw_device_ctx.is_null()
            || self.damage.in_a_row > LOST_IN_A_ROW
        {
            return Err(e.into());
        }
        self.damage.lost += 1;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::VideoDecoder;
    use crate::index::{build_frame_index, tests_support::fixture};
    use crate::sequence::MediaSource;

    #[test]
    fn a_damaged_frame_shows_a_neighbour_and_costs_no_other_frame() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let index = build_frame_index(&file).unwrap();
        let open = || VideoDecoder::open_with(&file, index.clone(), false).unwrap();
        let count = index.frame_count();
        let read = |dec: &mut VideoDecoder, n: usize| dec.frame_rgba(n, None).unwrap().rgba;
        let mut dec = open();
        let whole: Vec<_> = (0..count).map(|n| read(&mut dec, n)).collect();
        drop(dec);

        let mut input = crate::probe::open_input(&MediaSource::file(&file)).unwrap();
        let mut packets = Vec::new();
        while let Some(packet) = input.read_packet().unwrap() {
            packets.push((packet.pos as usize, packet.size as usize));
        }
        drop(input);
        let mut bytes = std::fs::read(&file).unwrap();
        let key = index.nearest_keyframe_at_or_before(count - 1);
        for (at, size) in [packets[key - 20], packets[key]] {
            bytes[at..at + size].fill(0);
        }
        std::fs::write(&file, &bytes).unwrap();

        let mut dec = open();
        let played: Vec<_> = (0..count).map(|n| read(&mut dec, n)).collect();
        let untouched = key - 24;
        assert!(played[..untouched] == whole[..untouched]);
        let mut dec = open();
        for n in (untouched..count).rev() {
            assert!(read(&mut dec, n) == played[n], "frame {n}");
        }
    }
}
