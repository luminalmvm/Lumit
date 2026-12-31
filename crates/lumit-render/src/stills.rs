use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lumit_media::decode::{DecodedFrame, VideoDecoder};
use lumit_media::sequence::MediaSource;
use web_time::Instant;

const PER_FILE: usize = 2;
const MOST: usize = 4;
const KEPT_FOR: Duration = Duration::from_millis(1000);

struct Kept {
    source: MediaSource,
    decoder: Box<VideoDecoder>,
    next: u64,
    since: Instant,
}

struct Waiting {
    ticket: u64,
    source: MediaSource,
    frame: u64,
}

struct Desk {
    kept: Vec<Kept>,
    out: Vec<MediaSource>,
    waiting: Vec<Waiting>,
    tickets: u64,
    sweeping: bool,
}

static DESK: Mutex<Desk> = Mutex::new(Desk {
    kept: Vec::new(),
    out: Vec::new(),
    waiting: Vec::new(),
    tickets: 0,
    sweeping: false,
});
static CHANGED: Condvar = Condvar::new();

fn desk() -> MutexGuard<'static, Desk> {
    DESK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn reach(next: u64, frame: u64) -> (bool, u64) {
    (frame < next, frame.abs_diff(next))
}

impl Desk {
    fn nearest(&self, source: &MediaSource, frame: u64) -> Option<usize> {
        (0..self.kept.len())
            .filter(|&i| self.kept[i].source == *source)
            .min_by_key(|&i| reach(self.kept[i].next, frame))
    }

    fn is_mine(&self, at: usize, ticket: u64) -> bool {
        let kept = &self.kept[at];
        self.waiting
            .iter()
            .filter(|w| w.source == kept.source)
            .min_by_key(|w| (reach(kept.next, w.frame), w.ticket))
            .is_none_or(|w| w.ticket == ticket)
    }

    fn may_open(&self, source: &MediaSource) -> bool {
        self.out.len() < MOST && self.out.iter().filter(|out| *out == source).count() < PER_FILE
    }

    fn make_room(&mut self) -> Vec<Kept> {
        let over = (self.kept.len() + self.out.len() + 1).saturating_sub(MOST);
        self.kept.drain(..over.min(self.kept.len())).collect()
    }
}

struct Lease<'a> {
    source: &'a MediaSource,
    decoder: Option<Box<VideoDecoder>>,
    next: u64,
}

impl<'a> Lease<'a> {
    fn take(source: &'a MediaSource, frame: u64) -> Self {
        let mut desk = desk();
        desk.tickets += 1;
        let ticket = desk.tickets;
        desk.waiting.push(Waiting {
            ticket,
            source: source.clone(),
            frame,
        });
        let (decoder, dropped) = loop {
            let near = desk.nearest(source, frame);
            if let Some(at) = near.filter(|&at| desk.is_mine(at, ticket)) {
                break (Some(desk.kept.remove(at).decoder), Vec::new());
            }
            if desk.may_open(source) {
                break (None, desk.make_room());
            }
            desk = CHANGED.wait(desk).unwrap_or_else(PoisonError::into_inner);
        };
        desk.waiting.retain(|w| w.ticket != ticket);
        desk.out.push(source.clone());
        drop(desk);
        CHANGED.notify_all();
        drop(dropped);
        Self {
            source,
            decoder,
            next: 0,
        }
    }

    fn read(&mut self, frame: u64, width: Option<u32>) -> Option<DecodedFrame> {
        let mut decoder = match self.decoder.take().filter(|d| d.uses_current_preference()) {
            Some(decoder) => decoder,
            None => {
                let index = crate::media_index::load_or_build_index(self.source).ok()?;
                Box::new(VideoDecoder::open(self.source, index).ok()?)
            }
        };
        let last = decoder.frame_count().checked_sub(1)?;
        let n = usize::try_from(frame).unwrap_or(last).min(last);
        let picture = decoder.frame_rgba(n, width).ok()?;
        self.next = n as u64 + 1;
        self.decoder = Some(decoder);
        Some(picture)
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut left = Vec::new();
        let mut desk = desk();
        if let Some(at) = desk.out.iter().position(|out| out == self.source) {
            desk.out.swap_remove(at);
        }
        if let Some(decoder) = self.decoder.take() {
            desk.kept.push(Kept {
                source: self.source.clone(),
                decoder,
                next: self.next,
                since: Instant::now(),
            });
            if !desk.sweeping {
                desk.sweeping = std::thread::Builder::new()
                    .name("lumit-stills".into())
                    .spawn(sweep)
                    .is_ok();
                if !desk.sweeping {
                    left = std::mem::take(&mut desk.kept);
                }
            }
        }
        drop(desk);
        CHANGED.notify_all();
        drop(left);
    }
}

fn sweep() {
    loop {
        std::thread::sleep(KEPT_FOR / 4);
        let mut desk = desk();
        let (old, kept): (Vec<Kept>, Vec<Kept>) = std::mem::take(&mut desk.kept)
            .into_iter()
            .partition(|k| k.since.elapsed() >= KEPT_FOR);
        desk.kept = kept;
        desk.sweeping = !desk.kept.is_empty();
        let done = !desk.sweeping;
        drop(desk);
        drop(old);
        if done {
            return;
        }
    }
}

pub fn frame(source: &MediaSource, frame: u64, width: Option<u32>) -> Option<DecodedFrame> {
    let source = source.clone().stamped();
    let mut lease = Lease::take(&source, frame);
    let again = lease.decoder.is_some();
    lease
        .read(frame, width)
        .or_else(|| again.then(|| lease.read(frame, width)).flatten())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lumit_media::encode::{BitDepth, Encoder, Metadata, VideoCodec, VideoSettings};

    #[test]
    fn many_asked_at_once_are_each_the_frame_asked_for_and_nothing_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        let settings = VideoSettings {
            codec: VideoCodec::H264,
            width: 320,
            height: 192,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: Default::default(),
            depth: BitDepth::Eight,
        };
        let mut encoder = Encoder::open(&path, Some(&settings), None, &Metadata::new()).unwrap();
        for n in 0..60u8 {
            encoder.write_rgba(&[n * 4; 320 * 192 * 4]).unwrap();
        }
        encoder.finish().unwrap();
        drop(encoder);

        let source = MediaSource::from(path.clone()).stamped();
        let index = lumit_media::index::build_frame_index(&path).unwrap();
        let mut plain = VideoDecoder::open(&source, index).unwrap();
        let wanted: Vec<_> = (0..60)
            .map(|n| plain.frame_rgba(n, Some(64)).unwrap().rgba)
            .collect();
        std::thread::scope(|scope| {
            for thread in 0..8u64 {
                let (source, wanted) = (&source, &wanted);
                scope.spawn(move || {
                    for step in 0..12u64 {
                        let n = (thread * 17 + step * 23) % 60;
                        let got = frame(source, n, Some(64)).unwrap();
                        assert!(got.rgba == wanted[n as usize], "frame {n}");
                    }
                });
            }
        });
        let past = frame(&source, 500, Some(64)).unwrap();
        assert!(past.rgba == wanted[59]);
        assert!(frame(&dir.path().join("none.mp4").into(), 0, None).is_none());
        std::thread::sleep(KEPT_FOR * 2);
        let desk = desk();
        assert!(desk.kept.iter().all(|kept| kept.source != source));
        assert!(desk.waiting.is_empty() && !desk.out.contains(&source));
    }
}
