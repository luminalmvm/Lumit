use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::sync::Arc;

use super::{Decoded, Job, Prefetched};
use crate::decode::coming::Key;
use crate::decode::on_card::{Card, Opened};
use crate::decode::OpenDecoders;
use crate::headless::PrefetchWant;

const RECENT: usize = 96;

pub(super) struct Reader<'a> {
    done: &'a SyncSender<Prefetched>,
    settled: &'a dyn Fn(Key),
    ledger: Option<Arc<lumit_budget::Ledger>>,
    // Never more than the one decoder: every want here is for one file.
    decoders: OpenDecoders,
    // The widths already read by the file's own reader. Such a file is a
    // still, and every coming frame asks for it again, unless it is a run of
    // EXRs, whose frames are each their own.
    read: HashSet<(Option<usize>, Option<u32>)>,
    // The file this stream is reading. An item whose file has changed, as
    // one relinked or one whose stand-in gave way to the original has, is
    // opened again rather than read on from the old file.
    source: Option<lumit_media::sequence::MediaSource>,
    index: Option<lumit_media::index::FrameIndex>,
    recent: VecDeque<(usize, Option<u32>)>,
    #[cfg(not(target_arch = "wasm32"))]
    pictures_only: bool,
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        done: &'a SyncSender<Prefetched>,
        card: Card,
        settled: &'a dyn Fn(Key),
    ) -> Self {
        Self {
            done,
            settled,
            decoders: OpenDecoders::on_card(&card),
            ledger: card.ledger,
            read: HashSet::new(),
            source: None,
            index: None,
            recent: VecDeque::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pictures_only: false,
        }
    }

    fn follow(&mut self, want: &PrefetchWant) {
        if self.source.as_ref() != Some(&want.source) {
            if self.source.is_some() {
                self.decoders.close(want.item);
                self.read.clear();
            }
            self.source = Some(want.source.clone());
            self.index = None;
            self.recent.clear();
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.pictures_only = false;
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn planes(&mut self, want: &PrefetchWant) -> Option<Decoded> {
        let size = want.planes.filter(|_| !self.pictures_only)?;
        match self.decoders.planes_want(want, size) {
            Ok(planes) => Some(Decoded::Planes(planes)),
            Err(none) => {
                self.pictures_only = none.whole_file;
                None
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn planes(&mut self, _: &PrefetchWant) -> Option<Decoded> {
        None
    }

    pub(super) fn frame(&mut self, wants: &[PrefetchWant], lent: Option<Box<Opened>>) {
        if let (Some(want), Some(opened)) = (wants.first(), lent) {
            self.follow(want);
            self.decoders.borrow(want.item, *opened);
        }
        for want in wants {
            self.decode(want);
            (self.settled)(super::key_of(want));
        }
    }

    fn decode(&mut self, want: &PrefetchWant) {
        super::yield_to_render();
        self.follow(want);
        // One layer of a layered file, or an Illustrator document, is
        // read by the file's own reader, as the render reads it. ffmpeg
        // would hand back the flattened picture of the one and can't open
        // the other.
        let decoded = if lumit_media::reads_own(&want.source) {
            let frame = want.source.sequence_fps.map(|_| want.frame);
            if !self.read.insert((frame, want.target_width)) {
                return;
            }
            match lumit_media::read_own(&want.source, want.frame, want.target_width) {
                Some(Ok(out)) => Decoded::Picture(out),
                _ => return,
            }
        } else if let Some(planes) = self.planes(want) {
            planes
        } else {
            match self.decoders.decode_want(want) {
                Some(out) => Decoded::Picture(out),
                None => return,
            }
        };
        let held = match &self.ledger {
            Some(ledger) => {
                match ledger.try_reserve(lumit_budget::Tier::Ram, decoded.bytes() as u64) {
                    Some(held) => Some(held),
                    None => return,
                }
            }
            None => None,
        };
        // Full means nobody is collecting, and the picture is let go.
        let sent = self.done.try_send(Prefetched {
            item: want.item,
            source: want.source.clone(),
            frame: want.frame,
            target_width: want.target_width,
            decoded,
            held,
        });
        if sent.is_ok() {
            if self.recent.len() >= RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back((want.frame, want.target_width));
        }
    }

    fn keyframe(&mut self, want: &PrefetchWant) -> Option<usize> {
        if !want.source.interpret.is_plain() || lumit_media::reads_own(&want.source) {
            return None;
        }
        if self.index.is_none() {
            self.index = crate::media_index::load_or_build_index(want.source.clone()).ok();
        }
        self.index
            .as_ref()
            .map(|index| index.nearest_keyframe_at_or_before(want.frame))
    }

    fn sent(&self, want: &PrefetchWant) -> bool {
        self.recent.contains(&(want.frame, want.target_width))
    }

    pub(super) fn scrub(&mut self, list: Vec<PrefetchWant>, jobs: &Receiver<Job>) {
        let mut list: VecDeque<PrefetchWant> = list.into();
        let mut first = true;
        loop {
            loop {
                match jobs.try_recv() {
                    Ok(Job::Frame(frame, lent)) => self.frame(&frame, lent),
                    Ok(Job::Scrub(newer)) => list = newer.into(),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            let Some(want) = list.pop_front() else {
                return;
            };
            self.follow(&want);
            if self.sent(&want) {
                continue;
            }
            let key = if first { None } else { self.keyframe(&want) };
            first = false;
            let mut lowest = want.frame;
            while let Some(next) = list.front() {
                let same = next.frame + 1 == lowest
                    && next.target_width == want.target_width
                    && next.source == want.source;
                if !same || key.is_none() || self.keyframe(next) != key {
                    break;
                }
                lowest = next.frame;
                list.pop_front();
            }
            for frame in lowest..=want.frame {
                let one = PrefetchWant {
                    item: want.item,
                    source: want.source.clone(),
                    frame,
                    target_width: want.target_width,
                    planes: want.planes,
                };
                if !self.sent(&one) {
                    self.decode(&one);
                }
            }
        }
    }
}
