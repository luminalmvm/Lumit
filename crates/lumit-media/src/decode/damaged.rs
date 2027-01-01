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
    begins: usize,
    pub(super) jumped: bool,
    pub(super) stood_in: bool,
}

impl Damage {
    pub(super) fn sought(&mut self) {
        self.lost = 0;
        self.in_a_row = 0;
        self.ahead = None;
        self.ended = false;
        self.jumped = true;
    }
}

pub(super) struct Walk {
    sought: bool,
    pub(super) skipped: bool,
    landing: bool,
    pub(super) dropped: Option<(i64, AVFrame)>,
    pub(super) before: Option<AVFrame>,
}

impl Walk {
    pub(super) fn new(sought: bool) -> Self {
        Self {
            sought,
            landing: sought,
            skipped: false,
            dropped: None,
            before: None,
        }
    }
}

impl VideoDecoder {
    pub(super) fn decode_exact_until(
        &mut self,
        n: usize,
        interrupted: impl Fn() -> bool,
    ) -> Result<AVFrame, MediaError> {
        loop {
            match self.decode_exact_once(n, &interrupted) {
                Ok(frame) => return Ok(frame),
                Err(MediaError::Interrupted) => return Err(MediaError::Interrupted),
                Err(err)
                    if !self.keep_surface
                        && !self.decoder.hw_device_ctx.is_null()
                        && self.index.pts_of_frame(n).is_some() =>
                {
                    if interrupted() {
                        return Err(MediaError::Interrupted);
                    }
                    self.fallback(&err)?;
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn decode_exact_once(
        &mut self,
        n: usize,
        interrupted: &impl Fn() -> bool,
    ) -> Result<AVFrame, MediaError> {
        let n = n.max(self.damage.begins);
        let first = self.index.first_keyframe().filter(|&first| first > n);
        match (self.decode_near(n, interrupted), first) {
            (Err(MediaError::Interrupted), _) => Err(MediaError::Interrupted),
            (Err(_), Some(first)) => {
                let frame = self.decode_near(first, interrupted)?;
                self.damage.begins = first;
                Ok(frame)
            }
            (done, _) => done,
        }
    }

    fn decode_near(
        &mut self,
        n: usize,
        interrupted: &impl Fn() -> bool,
    ) -> Result<AVFrame, MediaError> {
        for _ in 0..KEYFRAME_TRIES {
            if interrupted() {
                return Err(MediaError::Interrupted);
            }
            if let Some(frame) = self.walk_to(n, interrupted)? {
                return Ok(frame);
            }
        }
        Err(MediaError::Ffmpeg(format!("nothing reads near frame {n}")))
    }

    pub(super) fn seek_to(&mut self, key: usize, target: i64) -> Result<bool, MediaError> {
        let back = ffi::AVSEEK_FLAG_BACKWARD as i32;
        let Err(e) = self.input.seek(self.stream_index, target, back) else {
            return Ok(true);
        };
        let nothing_there = e.raw_error() == Some(ffi::AVERROR(ffi::EPERM));
        if nothing_there && self.distrust(key) {
            return Ok(false);
        }
        if key > 0 || !nothing_there {
            return Err(e.into());
        }
        let any = back | ffi::AVSEEK_FLAG_ANY as i32;
        self.input.seek(self.stream_index, target, any)?;
        Ok(true)
    }

    pub(super) fn sound_keyframe(&self, n: usize) -> Result<(usize, i64), MediaError> {
        let mut at = n;
        loop {
            let (frame, pts) = self
                .index
                .seek_anchor(at)
                .ok_or_else(|| MediaError::Ffmpeg("index inconsistent".into()))?;
            if frame == 0 || !self.damage.unsound.contains(&frame) {
                return Ok((frame, pts));
            }
            at = frame - 1;
        }
    }

    pub(super) fn missed_keyframe(
        &mut self,
        key: usize,
        key_pts: i64,
        walk: &mut Walk,
        pts: i64,
    ) -> bool {
        std::mem::take(&mut walk.landing)
            && self.damage.lost > 0
            && pts > key_pts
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
        let overshot = walk.dropped.is_some() || next.is_ok() || self.damage.ended;
        if walk.sought && walk.before.is_none() && overshot && self.distrust(key) {
            return Ok(None);
        }
        let on_card = !self.decoder.hw_device_ctx.is_null();
        let whole = self.damage.lost == 0;
        let own_way = on_card || self.run.is_some();
        if own_way || whole && next.is_err() && !self.damage.ended {
            return Err(match next {
                Ok((got, _)) => {
                    MediaError::Ffmpeg(format!("seek overshot: wanted pts {want}, got {got}"))
                }
                Err(e) => e,
            });
        }
        if whole && !walk.sought {
            return Ok(None);
        }
        if walk.sought && walk.before.is_none() && self.distrust(key) {
            return Ok(None);
        }
        let held = self.last.take().filter(|_| !walk.sought);
        let near = walk.before.or(held.map(|(_, frame)| frame));
        let alone = walk.dropped.is_none();
        let next = next.map(|next| match walk.dropped {
            Some(sooner) if sooner.0 > want && sooner.0 < next.0 => sooner.1,
            _ => next.1,
        });
        let frame = match (&near, &next) {
            (Some(frame), _) | (None, Ok(frame)) => frame.clone(),
            (None, Err(_)) => return next.map(Some),
        };
        if let (Ok(next), true) = (next, alone) {
            self.damage.ahead = Some(next);
            self.next_sequential = Some(n + 1);
        }
        self.last = Some((want, frame.clone()));
        self.damage.stood_in = true;
        Ok(Some(frame))
    }

    pub(super) fn note_lost(&self, n: usize) {
        let path = &self.src.path;
        let begun = self.index.first_keyframe().is_none_or(|first| first <= n);
        crate::sequence::note_frame(
            path,
            || PathBuf::from(format!("{} (frame {n})", path.display())),
            begun && self.damage.stood_in && self.damage.lost > 0,
        );
    }

    pub(super) fn next_decoded_frame(
        &mut self,
        want_pts: i64,
        interrupted: &impl Fn() -> bool,
        skipped: &mut bool,
    ) -> Result<AVFrame, MediaError> {
        if let Some(frame) = self.damage.ahead.take() {
            return Ok(frame);
        }
        loop {
            match self.decoder.receive_frame() {
                Ok(mut frame) => {
                    self.damage.in_a_row = 0;
                    if self.decoder.codec_id == ffi::AV_CODEC_ID_CFHD {
                        let shown = i32::try_from(self.stored.0).unwrap_or(i32::MAX);
                        frame.set_width(frame.width.min(shown));
                    }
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
            if let Some(packet) = &packet {
                self.restart_on(packet)?;
                *skipped |= self.pass_over(packet.pts, want_pts);
            }
            if let Err(e) = self.decoder.send_packet(packet.as_ref()) {
                self.carry_on(e)?;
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
    use crate::index::build_frame_index;
    use crate::index::tests_support::{ffmpeg_bin, fixture};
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

    #[test]
    fn a_recording_cut_between_keyframes_opens_on_its_first_whole_picture() {
        let Some(bin) = ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let whole = dir.path().join("whole.ts");
        let made = std::process::Command::new(bin)
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc2=s=128x96:r=25:d=4")
            .args("-c:v mpeg2video -b:v 2M -g 12 -bf 2 -pat_period 0.02".split(' '))
            .arg(&whole)
            .status();
        assert!(made.unwrap().success());
        let mut input = crate::probe::open_input(&MediaSource::file(&whole)).unwrap();
        let mut packets = Vec::new();
        while let Some(packet) = input.read_packet().unwrap() {
            let key = packet.flags & super::ffi::AV_PKT_FLAG_KEY as i32 != 0;
            packets.push((packet.pos as usize, key));
        }
        drop(input);
        let bytes = std::fs::read(&whole).unwrap();
        let key = (20..packets.len()).find(|&n| packets[n].1).unwrap();
        for from in [key, key - 9] {
            let file = dir.path().join(format!("{from}.ts"));
            std::fs::write(&file, &bytes[packets[from].0..]).unwrap();
            let index = build_frame_index(&file).unwrap();
            let first = index.first_keyframe().unwrap();
            assert!(first > 0, "cut at {from}");
            let mut dec = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
            let mut read = |n: usize| dec.frame_rgba(n, None).unwrap().rgba;
            let shown = read(first);
            assert!(read(first + 1) != shown);
            for n in (0..first).rev().chain(0..first) {
                assert!(read(n) == shown, "cut at {from}, frame {n}");
            }
        }
        assert!(crate::sequence::unreadable_frames()
            .iter()
            .all(|(source, _)| !source.starts_with(dir.path())));
    }
}
