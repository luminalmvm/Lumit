use super::{cached, save, Reader, Run};
use crate::color_index::FRAMES;
use lumit_media::sequence::MediaSource;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

// With long, hardware-decoded footage a single reader leaves the video
// engine idle while a surface is downloaded and its color is measured.
// Two more readers run consecutive frame ranges on the same device.
// Return pages in presentation order, regardless of completion order.
const STRIPE: u32 = 20;
const LEASE: Duration = Duration::from_millis(350);
type Lease = Arc<Mutex<Option<Instant>>>;

struct StripeJob {
    source: MediaSource,
    path: Option<PathBuf>,
    start: u32,
    end: u32,
    lease: Lease,
    reply: mpsc::Sender<Run>,
}

fn stripe_worker(rx: mpsc::Receiver<StripeJob>) {
    let mut reader: Option<Reader> = None;
    loop {
        let job = match rx.recv_timeout(Duration::from_secs(8)) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                reader = None;
                continue;
            }
        };
        for page in job.start..job.end {
            if !job
                .lease
                .lock()
                .ok()
                .and_then(|v| *v)
                .is_some_and(|t| t.elapsed() < LEASE)
            {
                break;
            }
            let run = job
                .path
                .as_deref()
                .and_then(|p| cached(p, page, 1))
                .map(|colors| (colors, false))
                .or_else(|| {
                    if !reader.as_ref().is_some_and(|r| r.source == job.source) {
                        reader = Reader::open(job.source.clone());
                    }
                    let r = reader.as_mut()?;
                    if !r.accelerated() {
                        return None;
                    }
                    let colors = r.page(page)?;
                    if let Some(p) = &job.path {
                        let _ = save(p, page, &colors);
                    }
                    Some((colors, true))
                });
            let Some(run) = run else { break };
            if job.reply.send(run).is_err() {
                break;
            }
        }
    }
}

struct Stripe {
    next: u32,
    end: u32,
    rx: mpsc::Receiver<Run>,
    held: Option<Run>,
}

impl Stripe {
    fn take(&mut self, pages: u32) -> Option<Run> {
        let (mut colors, built) = self.held.take().or_else(|| self.rx.recv().ok())?;
        self.next += 1;
        for _ in 1..pages {
            let Ok((more, fresh)) = self.rx.try_recv() else {
                break;
            };
            if fresh != built {
                self.held = Some((more, fresh));
                break;
            }
            colors.extend(more);
            self.next += 1;
        }
        Some((colors, built))
    }
}

struct Window {
    key: String,
    from: u32,
    until: u32,
    lease: Lease,
    stripes: Vec<Stripe>,
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Ok(mut t) = self.lease.lock() {
            *t = None;
        }
    }
}

#[derive(Default)]
pub(super) struct ReadAhead {
    lanes: Vec<mpsc::SyncSender<StripeJob>>,
    window: Option<Window>,
}

impl ReadAhead {
    pub(super) fn take(&mut self, key: &str, page: u32, pages: u32) -> Option<Run> {
        let w = self.window.as_mut()?;
        if w.key != key || !(w.from..w.until).contains(&page) {
            self.window = None;
            return None;
        }
        if let Ok(mut t) = w.lease.lock() {
            *t = Some(Instant::now());
        }
        w.stripes
            .iter_mut()
            .find(|s| s.next == page && page < s.end)?
            .take(pages)
    }

    pub(super) fn start(
        &mut self,
        reader: &Reader,
        key: &str,
        path: Option<&Path>,
        page: u32,
        pages: u32,
    ) {
        if self.window.is_some()
            || pages <= STRIPE
            || !reader.accelerated()
            || reader.frames < 64 * 1024
        {
            return;
        }
        if self.lanes.is_empty() {
            for _ in 0..2 {
                let (tx, rx) = mpsc::sync_channel(1);
                if std::thread::Builder::new()
                    .name("frame color range".into())
                    .spawn(move || stripe_worker(rx))
                    .is_ok()
                {
                    self.lanes.push(tx);
                }
            }
        }
        let lease = Arc::new(Mutex::new(Some(Instant::now())));
        let until = page
            .saturating_add(pages.min(STRIPE * 3))
            .min(reader.frames.div_ceil(FRAMES) as u32);
        let mut stripes = Vec::new();
        for (i, lane) in self.lanes.iter().enumerate() {
            let start = page.saturating_add(STRIPE * (i as u32 + 1));
            let end = start.saturating_add(STRIPE).min(until);
            if start >= end {
                break;
            }
            let (reply, rx) = mpsc::channel();
            let job = StripeJob {
                source: reader.source.clone(),
                path: path.map(Path::to_owned),
                start,
                end,
                lease: lease.clone(),
                reply,
            };
            if lane.try_send(job).is_ok() {
                stripes.push(Stripe {
                    next: start,
                    end,
                    rx,
                    held: None,
                });
            }
        }
        self.window = Some(Window {
            key: key.to_owned(),
            from: page,
            until,
            lease,
            stripes,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn buffered_pages_keep_order_and_separate_disk_hits_from_new_colors() {
        let (tx, rx) = mpsc::channel();
        for (page, fresh) in [(7, true), (8, true), (9, false), (10, true)] {
            tx.send((vec![page; FRAMES], fresh)).unwrap();
        }
        let mut stripe = Stripe {
            next: 7,
            end: 11,
            rx,
            held: None,
        };
        let run = stripe.take(1).unwrap();
        assert_eq!(run, (vec![7; FRAMES], true));
        assert_eq!(stripe.take(3), Some((vec![8; FRAMES], true)));
        assert_eq!(stripe.take(2), Some((vec![9; FRAMES], false)));
        assert_eq!(stripe.take(1), Some((vec![10; FRAMES], true)));
        assert_eq!(stripe.next, 11);
    }

    #[test]
    fn seeking_outside_the_window_releases_all_readers() {
        let lease = Arc::new(Mutex::new(Some(Instant::now())));
        let mut ahead = ReadAhead {
            lanes: vec![],
            window: Some(Window {
                key: "asset".into(),
                from: 10,
                until: 20,
                lease: lease.clone(),
                stripes: vec![],
            }),
        };
        assert_eq!(ahead.take("asset", 22, 4), None);
        assert!(lease.lock().unwrap().is_none());
    }
}
