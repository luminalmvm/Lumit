use std::collections::HashMap;
use std::sync::Arc;

use uuid::Uuid;

use super::{on_card, CachedFrame, CompJob, DecodePool, FrameCacheKey, FramePixels, LiveStill};
use super::{OpenDecoders, Request};

type Stamp = Option<(u64, std::time::SystemTime)>;

pub(super) fn filed(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    req: &Request,
    (out, frame, stamp): (lumit_media::decode::DecodedFrame, usize, Stamp),
    keep: bool,
) -> FramePixels {
    let rgba = Arc::new(out.rgba);
    if keep {
        if req.frame == 0 && req.source.sequence_fps.is_none() && req.channels.is_none() {
            decoders.live_stills.insert(
                req.item,
                LiveStill {
                    target_width: req.target_width,
                    width: out.width,
                    height: out.height,
                    format: out.format,
                    rgba: Arc::downgrade(&rgba),
                },
            );
        }
        cache.insert(
            (req.item, req.frame, req.target_width, req.channels.clone()),
            CachedFrame {
                width: out.width,
                height: out.height,
                rgba: Arc::clone(&rgba),
                format: out.format,
                once: false,
                stamp,
            },
        );
    }
    FramePixels {
        width: out.width,
        height: out.height,
        rgba,
        format: out.format,
        frame,
        item: req.item,
    }
}

pub(super) type Ready = HashMap<(Uuid, usize, Option<u32>), FramePixels>;

struct Group {
    item: Uuid,
    opened: Option<on_card::Opened>,
    wants: Vec<Request>,
    made: Vec<(usize, usize, lumit_media::decode::DecodedFrame, Stamp)>,
}

fn read(target: &on_card::Target, g: &mut Group, stop: &dyn Fn() -> bool) {
    for (i, req) in g.wants.iter().enumerate() {
        if stop() {
            return;
        }
        let stamp = req.source.frame_stamp(req.frame);
        let made = match lumit_media::read_own(&req.source, req.frame, req.target_width) {
            Some(out) => out.ok().map(|out| (req.frame, out)),
            None => {
                if g.opened.is_none() {
                    g.opened = crate::media_index::load_or_build_index(&req.source)
                        .and_then(|index| on_card::open(target, &req.source, index))
                        .ok();
                }
                g.opened.as_mut().and_then(|dec| {
                    let frame = req.frame.min(dec.frame_count().saturating_sub(1));
                    dec.frame_or_stand_in(frame, req.target_width)
                        .ok()
                        .map(|out| (frame, out))
                })
            }
        };
        if let Some((frame, out)) = made {
            g.made.push((i, frame, out, stamp));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_all(target: &on_card::Target, groups: &mut [Group]) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let cells: Vec<std::sync::Mutex<&mut Group>> =
        groups.iter_mut().map(std::sync::Mutex::new).collect();
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(cells.len());
    let left = AtomicUsize::new(workers);
    let render = std::thread::current();
    std::thread::scope(|s| {
        for _ in 0..workers {
            let spawned = std::thread::Builder::new().spawn_scoped(s, || {
                while let Some(cell) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Ok(mut g) = cell.lock() {
                        read(target, &mut g, &|| stop.load(Ordering::Relaxed));
                    }
                }
                left.fetch_sub(1, Ordering::Release);
                render.unpark();
            });
            if spawned.is_err() {
                left.fetch_sub(1, Ordering::Release);
            }
        }
        while left.load(Ordering::Acquire) > 0 {
            if crate::cancel::requested() {
                stop.store(true, Ordering::Relaxed);
            }
            std::thread::park_timeout(std::time::Duration::from_millis(1));
        }
    });
}

impl DecodePool {
    pub(super) fn decode_ahead(&mut self, jobs: &[CompJob]) -> Ready {
        let mut ready = Ready::new();
        let mut groups: Vec<Group> = Vec::new();
        for job in jobs.iter().filter(|j| !j.slate && j.channels.is_none()) {
            let want = (job.item, job.source_frame, job.target_width, None);
            let stamp = job.source.frame_stamp(job.source_frame);
            let pixels = |width, height, rgba: &Arc<Vec<u8>>, format| FramePixels {
                width,
                height,
                rgba: Arc::clone(rgba),
                format,
                frame: job.source_frame,
                item: job.item,
            };
            let held = self.frame_cache.peek(&want).map(|hit| hit.stamp == stamp);
            if held == Some(false) {
                self.decoders.close(job.item);
            }
            if let Some(hit) = self.frame_cache.peek(&want).filter(|_| held == Some(true)) {
                if !hit.once {
                    let px = pixels(hit.width, hit.height, &hit.rgba, hit.format);
                    ready.insert((job.item, job.source_frame, job.target_width), px);
                }
                continue;
            }
            let still = job.source_frame == 0 && job.source.sequence_fps.is_none();
            let live = self
                .decoders
                .live_stills
                .get(&job.item)
                .filter(|s| still && s.target_width == job.target_width)
                .and_then(|s| Some((s.width, s.height, s.format, s.rgba.upgrade()?)));
            if let Some((w, h, format, rgba)) = live {
                ready.insert(
                    (job.item, job.source_frame, job.target_width),
                    pixels(w, h, &rgba, format),
                );
                continue;
            }
            let req = Request {
                generation: 0,
                item: job.item,
                source: job.source.clone(),
                frame: job.source_frame,
                target_width: job.target_width,
                slate: None,
                channels: None,
            };
            match groups.iter_mut().find(|g| g.item == job.item) {
                Some(g)
                    if g.wants
                        .iter()
                        .any(|r| (r.frame, r.target_width) == (want.1, want.2)) => {}
                Some(g) => g.wants.push(req),
                None => groups.push(Group {
                    item: job.item,
                    opened: None,
                    wants: vec![req],
                    made: Vec::new(),
                }),
            }
        }
        if groups.is_empty() {
            return ready;
        }
        for g in &mut groups {
            on_card::before_open(&mut self.decoders, g.item);
            g.opened = self.decoders.open.remove(&g.item).map(|(_, o)| o);
        }
        let stood_in = lumit_media::stand_ins();
        let target = &self.decoders.target;
        #[cfg(target_arch = "wasm32")]
        groups
            .iter_mut()
            .for_each(|g| read(target, g, &crate::cancel::requested));
        #[cfg(not(target_arch = "wasm32"))]
        read_all(target, &mut groups);
        let keep = lumit_media::stand_ins() == stood_in && !cfg!(target_arch = "wasm32");
        let frame = self.decoders.frame;
        for g in groups {
            if let Some(opened) = g.opened {
                self.decoders.open.insert(g.item, (frame, opened));
            }
            for (i, at, out, stamp) in g.made {
                let Some(req) = g.wants.get(i) else {
                    continue;
                };
                let px = filed(
                    &mut self.decoders,
                    &mut self.frame_cache,
                    req,
                    (out, at, stamp),
                    keep,
                );
                ready.insert((req.item, req.frame, req.target_width), px);
            }
        }
        ready
    }
}
