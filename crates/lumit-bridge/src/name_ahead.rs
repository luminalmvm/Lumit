use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;

use lumit_core::model::Document;
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;

use crate::names::{NameCache, NameKey};

const LEAD: u64 = 50;

struct Leash {
    at: AtomicU64,
    stop: AtomicBool,
}

pub(crate) struct NameAhead {
    key: NameKey,
    from: u64,
    step: u64,
    leash: Arc<Leash>,
    names: Receiver<(u64, u128)>,
    thread: Option<std::thread::Thread>,
}

impl Drop for NameAhead {
    fn drop(&mut self) {
        self.leash.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = &self.thread {
            thread.unpark();
        }
    }
}

impl NameAhead {
    fn covers(&self, key: NameKey, frame: u64, step: u64) -> bool {
        self.key == key
            && self.step == step
            && frame >= self.from
            && frame <= self.leash.at.load(Ordering::Relaxed).saturating_add(LEAD)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn name_ahead(
    names: &mut NameCache,
    renderer: &HeadlessRenderer,
    document: &Arc<Document>,
    key: NameKey,
    quality: Quality,
    frame: u64,
    last: u64,
    step: u64,
) {
    let step = step.max(1);
    if !names
        .ahead
        .as_ref()
        .is_some_and(|a| a.covers(key, frame, step))
    {
        let namer = renderer.frame_namer(document);
        let leash = Arc::new(Leash {
            at: AtomicU64::new(frame),
            stop: AtomicBool::new(false),
        });
        let held = Arc::clone(&leash);
        let (tx, rx) = sync_channel(LEAD as usize);
        let comp = key.2;
        let thread = std::thread::Builder::new()
            .name("lumit-name-ahead".into())
            .spawn(move || {
                let mut next = frame.saturating_add(step);
                while next <= last && !held.stop.load(Ordering::Relaxed) {
                    if next > held.at.load(Ordering::Relaxed).saturating_add(LEAD) {
                        std::thread::park();
                        continue;
                    }
                    if let Some(base) = namer.base_name(comp, next, quality) {
                        if tx.send((next, base)).is_err() {
                            return;
                        }
                    }
                    next = next.saturating_add(step);
                }
            })
            .ok()
            .map(|handle| handle.thread().clone());
        names.ahead = Some(NameAhead {
            key,
            from: frame,
            step,
            leash,
            names: rx,
            thread,
        });
    }
    if let Some(ahead) = &names.ahead {
        ahead.leash.at.store(frame, Ordering::Relaxed);
        if let Some(thread) = &ahead.thread {
            thread.unpark();
        }
    }
    learn(names, renderer);
}

fn learn(names: &mut NameCache, renderer: &HeadlessRenderer) {
    let Some(ahead) = &names.ahead else {
        return;
    };
    let key = ahead.key;
    let named: Vec<(u64, u128)> = ahead.names.try_iter().collect();
    for (frame, base) in named {
        names.learn(key, frame, renderer.named_under_view(base));
    }
}
