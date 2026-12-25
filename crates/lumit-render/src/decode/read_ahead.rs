#![cfg(not(target_arch = "wasm32"))]

use super::*;

const READ_AHEAD: usize = 2;

pub(super) fn read_ahead(
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    jobs: &[impl std::borrow::Borrow<CompJob>],
) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{sync_channel, RecvTimeoutError};

    let mut wanted: Vec<&CompJob> = Vec::new();
    for job in jobs {
        let job = job.borrow();
        let piece = !job.slate
            && job.channels.is_none()
            && job
                .source
                .source_layer
                .and_then(|l| l.ai)
                .is_some_and(lumit_media::ai::is_piece)
            && lumit_media::ai::is_ai(job.source.on_disk());
        if !piece {
            continue;
        }
        let key = FrameCacheKey::Footage(job.item, job.source_frame, job.target_width, None);
        let stamp = job.source.frame_stamp(job.source_frame);
        let cached = cache.peek(&key).is_some_and(|hit| hit.stamp == stamp);
        let twice = wanted.iter().any(|w| {
            (w.item, w.source_frame, w.target_width)
                == (job.item, job.source_frame, job.target_width)
        });
        if !cached && !twice {
            wanted.push(job);
        }
    }
    if wanted.len() < 2 {
        return;
    }
    let stood_in = lumit_media::stand_ins();
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (send, receive) = sync_channel(READ_AHEAD);
    std::thread::scope(|scope| {
        for _ in 0..READ_AHEAD {
            let (send, next, stop, wanted) = (send.clone(), &next, &stop, &wanted);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = wanted.get(at) else {
                        break;
                    };
                    let read =
                        lumit_media::read_own(&job.source, job.source_frame, job.target_width);
                    if let Some(Ok(out)) = read {
                        if send.send((job, out)).is_err() {
                            break;
                        }
                    }
                }
            });
        }
        drop(send);
        loop {
            let read = receive.recv_timeout(std::time::Duration::from_millis(50));
            if crate::cancel::requested() || lumit_media::stand_ins() != stood_in {
                stop.store(true, Ordering::Relaxed);
                break;
            }
            let (job, out) = match read {
                Ok(read) => read,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            cache.insert(
                FrameCacheKey::Footage(job.item, job.source_frame, job.target_width, None),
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
        drop(receive);
    });
}
