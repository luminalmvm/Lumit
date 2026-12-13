#![cfg(not(target_arch = "wasm32"))]

use super::*;

const READ_AHEAD: usize = 2;

pub(super) fn read_ahead(
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    jobs: &[CompJob],
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    let mut wanted: Vec<&CompJob> = Vec::new();
    for job in jobs {
        let piece = !job.slate
            && job.channels.is_none()
            && job.source.source_layer.is_some()
            && lumit_media::ai::is_ai(job.source.on_disk());
        let key = (job.item, job.source_frame, job.target_width, None);
        let stamp = job.source.frame_stamp(job.source_frame);
        let cached = cache.peek(&key).is_some_and(|hit| hit.stamp == stamp);
        let twice = wanted.iter().any(|w| {
            (w.item, w.source_frame, w.target_width)
                == (job.item, job.source_frame, job.target_width)
        });
        if piece && !cached && !twice {
            wanted.push(job);
        }
    }
    if wanted.len() < 2 {
        return;
    }
    let stood_in = lumit_media::stand_ins();
    let next = AtomicUsize::new(0);
    let read: Mutex<Vec<(usize, lumit_media::decode::DecodedFrame)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..READ_AHEAD {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = wanted.get(at) else {
                    break;
                };
                let out = lumit_media::read_own(&job.source, job.source_frame, job.target_width);
                if let Some(Ok(out)) = out {
                    if let Ok(mut read) = read.lock() {
                        read.push((at, out));
                    }
                }
            });
        }
    });
    if lumit_media::stand_ins() != stood_in {
        return;
    }
    for (at, out) in read.into_inner().unwrap_or_default() {
        let Some(job) = wanted.get(at) else {
            continue;
        };
        cache.insert(
            (job.item, job.source_frame, job.target_width, None),
            CachedFrame {
                width: out.width,
                height: out.height,
                rgba: Arc::new(out.rgba),
                format: out.format,
                once: false,
                stamp: job.source.frame_stamp(job.source_frame),
            },
        );
    }
}
