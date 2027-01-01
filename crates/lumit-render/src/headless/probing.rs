use super::*;

/// [`Probe::Slate`] — none of them is an error, they are the states the slate
/// exists for. A readable file with no video stream (audio-only) is
/// [`Probe::NoVideo`] instead: also not an error, but the opposite treatment —
/// no slate, no picture at all, since flagging a valid audio-only source as
/// "missing" would be actively wrong. A clean video caches its exact rate and
/// frame count, warming the on-disk frame index so the decoder open reuses it.
pub(crate) fn probe_item(src: &lumit_media::sequence::MediaSource) -> Probe {
    if !lumit_media::is_file(src.on_disk()) {
        return Probe::Slate;
    }
    let Ok(probe) = crate::media_index::probe(src) else {
        return Probe::Slate;
    };
    let Some(video) = probe.video.as_ref() else {
        return Probe::NoVideo;
    };
    let Ok(index) = crate::media_index::load_or_build_index(src) else {
        return Probe::Slate;
    };
    Probe::Ok {
        fps: video.fps(),
        frames: index.frame_count(),
        width: video.width,
        height: video.height,
    }
}

/// Hand Measure the frame size of footage just probed, which the document
/// does not keep.
pub(super) fn note_frame(item: Uuid, probe: &Probe) {
    if let Probe::Ok { width, height, .. } = probe {
        lumit_core::fx::drivers::measure::note_footage_frame(item, *width, *height);
    }
}

impl HeadlessRenderer {
    pub(super) fn slate_unread(&mut self) -> bool {
        let Some((item, path)) = self.pool.take_unread() else {
            return false;
        };
        let probes = self.probes.get_mut();
        let held = [&mut probes.originals, &mut probes.proxies]
            .into_iter()
            .filter_map(|held| held.get_mut(&item))
            .find(|(src, _)| src.path == path);
        let Some((_, probe)) = held else {
            return false;
        };
        let &mut Probe::Ok {
            frames: ..=1,
            width,
            height,
            ..
        } = probe
        else {
            return false;
        };
        *probe = Probe::Damaged { width, height };
        lumit_media::sequence::note_still(&path);
        crate::decode::SLATED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    }
}

impl ProbeAhead {
    /// How many files may wait either side of the thread. A second of even
    /// the fastest cutting is a handful. Past it a file is left for the
    /// frame that first needs it.
    const WAITING: usize = 32;

    pub(super) fn start() -> Self {
        let (tx, jobs) = std::sync::mpsc::sync_channel::<(Uuid, lumit_media::sequence::MediaSource)>(
            Self::WAITING,
        );
        let (done, rx) = std::sync::mpsc::sync_channel(Self::WAITING);
        // A thread that will not start leaves every job unanswered, and
        // every file is then probed when its frame asks, as before.
        let _ = std::thread::Builder::new()
            .name("lumit-probe-ahead".into())
            .spawn(move || {
                while let Ok((item, src)) = jobs.recv() {
                    let probe = probe_item(&src);
                    let _ = done.try_send((item, src, probe));
                }
            });
        Self {
            tx,
            rx,
            asked: std::collections::HashSet::new(),
        }
    }

    pub(super) fn turn(&mut self, probes: &mut Probes, coming: &[&FootageItem]) {
        while let Ok((item, src, probe)) = self.rx.try_recv() {
            self.asked.remove(&item);
            note_frame(item, &probe);
            probes.originals.insert(item, (src, probe));
        }
        if self.asked.len() > 1024 {
            self.asked.clear();
        }
        for f in coming {
            let src = footage_source(f);
            let known = probes
                .originals
                .get(&f.id)
                .is_some_and(|(cached, _)| *cached == src);
            if !known && self.asked.insert(f.id) && self.tx.try_send((f.id, src)).is_err() {
                self.asked.remove(&f.id);
            }
        }
    }
}

impl SourceProbes for ProbeView<'_> {
    fn probe(&self, item: Uuid) -> SourceProbe {
        let Some(ProjectItem::Footage(f)) = self.doc.item(item) else {
            return SourceProbe::Unprobed;
        };
        let Ok(mut probes) = self.probes.try_borrow_mut() else {
            return SourceProbe::Unprobed;
        };
        // A proxy that is no longer in use is forgotten, so one attached
        // again later is probed again and not believed from last time.
        if self.doc.proxy_in_use(item).is_none() {
            probes.proxies.remove(&item);
        }
        // Checked against the source too, path and rate, so a relinked item
        // or a run of stills read at a new rate probes again rather than
        // keeping an answer about the old one.
        let src = footage_source(f);
        match probes.originals.get(&item) {
            Some((cached, probe)) if *cached == src => seen(Some(probe)),
            _ => {
                let probe = probe_item(&src);
                let answer = seen(Some(&probe));
                note_frame(item, &probe);
                probes.originals.insert(item, (src, probe));
                answer
            }
        }
    }

    fn proxy_probe(&self, item: Uuid) -> SourceProbe {
        let Some(proxy) = self.doc.proxy_in_use(item) else {
            return SourceProbe::Unprobed;
        };
        let Ok(mut probes) = self.probes.try_borrow_mut() else {
            return SourceProbe::Unprobed;
        };
        // A proxy is one file, never a numbered run: it stands in for the
        // whole of the original, however many files that was. It is a copy of
        // the same frames, so it is read the way its original is.
        let src = lumit_media::sequence::MediaSource {
            path: media_path(proxy),
            interpret: match self.doc.item(item) {
                Some(ProjectItem::Footage(f)) => crate::source::interpretation(f),
                _ => lumit_media::interpret::Interpretation::default(),
            },
            ..Default::default()
        }
        .stamped();
        match probes.proxies.get(&item) {
            Some((cached, probe)) if *cached == src => seen(Some(probe)),
            _ => {
                let probe = probe_item(&src);
                let answer = seen(Some(&probe));
                probes.proxies.insert(item, (src, probe));
                answer
            }
        }
    }
}

pub(crate) fn seen(probe: Option<&Probe>) -> SourceProbe {
    match probe {
        None => SourceProbe::Unprobed,
        Some(Probe::NoVideo) => SourceProbe::AudioOnly,
        Some(Probe::Slate) => SourceProbe::Missing,
        Some(&Probe::Damaged { width, height }) => SourceProbe::Damaged { width, height },
        Some(Probe::Ok {
            fps,
            frames,
            width,
            height,
        }) => SourceProbe::Video {
            fps: *fps,
            width: *width,
            height: *height,
            frames: *frames,
            // The has-audio question is answered by `AudioJobsBuilder`,
            // which probes for it separately; the picture path never asks.
            audio: false,
        },
    }
}

fn shown_footage<'a>(
    doc: &'a Document,
    comp: &'a Composition,
    t: f64,
    path: &mut Vec<Uuid>,
    out: &mut Vec<(Uuid, &'a lumit_core::model::Layer)>,
) {
    for l in &comp.layers {
        if l.audio_only || t < l.in_point.0.to_f64() || t >= l.out_point.0.to_f64() {
            continue;
        }
        match &l.kind {
            LayerKind::Footage { item } if !out.iter().any(|(i, _)| i == item) => {
                out.push((*item, l))
            }
            LayerKind::Precomp { comp: id } if !lumit_core::nesting::stops(path, id) => {
                if let Some(nested) = doc.comp(*id) {
                    let lt = lumit_core::time::layer_time(t, l.start_offset.0);
                    let st = lumit_core::model::nested_source_time(l, nested, lt);
                    path.push(*id);
                    shown_footage(doc, nested, st, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

pub(super) type StillAhead = (
    Uuid,
    lumit_media::sequence::MediaSource,
    Option<u32>,
    lumit_media::decode::DecodedFrame,
);

fn decode_still(
    src: lumit_media::sequence::MediaSource,
    item: Uuid,
    target_width: Option<u32>,
) -> std::sync::mpsc::Receiver<StillAhead> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("lumit-still-ahead".into())
        .spawn(move || {
            let out = match lumit_media::read_own(&src, 0, target_width) {
                Some(read) => read.ok(),
                None => crate::decode::OpenDecoders::default().decode_want(&PrefetchWant {
                    item,
                    source: src.clone(),
                    frame: 0,
                    target_width,
                    planes: None,
                }),
            };
            if let Some(out) = out {
                let _ = tx.send((item, src, target_width, out));
            }
        });
    rx
}

pub(super) type Stills = Vec<(
    Uuid,
    std::sync::mpsc::Receiver<StillAhead>,
    lumit_budget::Reservation,
)>;

pub(super) fn take_stills(stills: &mut Stills, pool: &mut DecodePool, jobs: &[&CompJob]) {
    for (item, rx, held) in std::mem::take(stills) {
        let got = if jobs.iter().any(|j| j.item == item && !j.slate) {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Ok(still) => Some(still),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    stills.push((item, rx, held));
                    None
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
            }
        };
        if let Some((item, src, width, out)) = got {
            pool.preload(item, &src, 0, width, out);
        }
    }
}

impl HeadlessRenderer {
    pub(super) fn probe_shown(&self, doc: &Document, comp: &Composition, t: f64, quality: Quality) {
        use rayon::prelude::*;
        let mut items = Vec::new();
        shown_footage(doc, comp, t, &mut vec![comp.id], &mut items);
        let shown: Vec<_> = items
            .into_iter()
            .filter_map(|(id, layer)| match doc.item(id) {
                Some(ProjectItem::Footage(f)) => Some((id, footage_source(f), layer)),
                _ => None,
            })
            .collect();
        let Ok(probes) = self.probes.try_borrow() else {
            return;
        };
        let wanted: Vec<_> = shown
            .iter()
            .map(|(id, src, _)| (*id, src.clone()))
            .filter(|(id, src)| {
                !probes
                    .originals
                    .get(id)
                    .is_some_and(|(known, _)| known == src)
            })
            .collect();
        drop(probes);
        let made: Vec<_> = wanted
            .into_par_iter()
            .map(|(id, src)| {
                let probe = probe_item(&src);
                (id, src, probe)
            })
            .collect();
        if let Ok(mut probes) = self.probes.try_borrow_mut() {
            for (id, src, probe) in made {
                note_frame(id, &probe);
                probes.originals.insert(id, (src, probe));
            }
        }
        let Ok(probes) = self.probes.try_borrow() else {
            return;
        };
        let mut stills = self.stills_ahead.borrow_mut();
        let shown_size = lumit_core::shown_size::ShownSize::new(doc);
        for (id, src, layer) in shown {
            let Some((
                _,
                Probe::Ok {
                    frames: 1,
                    width,
                    height,
                    ..
                },
            )) = probes.originals.get(&id)
            else {
                continue;
            };
            let shown = quality
                .shown_size
                .then(|| shown_size.largest_scale(layer))
                .flatten();
            let (natural, high) = (*width, *height);
            let width = quality.target_width_shown(natural, shown);
            if src.sequence_fps.is_none()
                && natural.max(high) <= lumit_core::largest_picture::side()
                && stills.len() < crate::decode::MAX_OPEN_DECODERS
                && !self.pool.holds_still(id, width)
                && !stills.iter().any(|(pending, ..)| *pending == id)
            {
                let bytes = u64::from(natural) * u64::from(high) * 8;
                if let Some(held) = self.ledger().try_reserve(lumit_budget::Tier::Ram, bytes) {
                    stills.push((id, decode_still(src, id, width), held));
                }
            }
        }
    }
}
