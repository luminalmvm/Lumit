use super::graph::{build_graph, GraphError};
use super::jobs::AudioJob;
use super::live::RackBakes;
use super::render::Render;
use lumit_audio::plan::MixPlan;
use lumit_audio::stream::{pool, Block, SampleStream, Source};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(super) fn sources<'a>(
    jobs: &'a [AudioJob],
    source_of: &dyn Fn(&AudioJob) -> Option<Arc<Source>>,
    rate: u32,
    offline: bool,
    bakes: &RackBakes,
    cancel: &AtomicBool,
) -> Result<Vec<(Arc<Source>, &'a AudioJob)>, GraphError> {
    let mut output = Vec::with_capacity(jobs.len());
    let mut placed = HashSet::new();
    let mut sources = HashMap::new();
    for job in jobs {
        if cancel.load(Ordering::Relaxed) {
            return Err(GraphError::Cancelled);
        }
        let Some(child) = &job.child else {
            if let Some(source) = source_of(job).filter(|s| s.rate() == rate) {
                output.push((source, job));
            }
            continue;
        };
        if !placed.insert(Arc::as_ptr(child)) {
            continue;
        }
        let Some(comp) = child.composition() else {
            continue;
        };
        let id = (Arc::as_ptr(&child.doc), std::ptr::from_ref(comp));
        if let Some(source) = sources.get(&id) {
            output.push((Arc::clone(source), job));
            continue;
        }
        let mut cache = RackBakes::default();
        cache.stamped(bakes.stamp);
        cache.preview = bakes.preview.clone();
        let (plan, _) = build_graph(
            &child.doc,
            comp,
            child.jobs.clone(),
            source_of,
            rate,
            comp.duration.0.to_f64(),
            &mut cache,
            None,
            offline,
            cancel,
            None,
        )?;
        let frames = plan.total_frames;
        let source = pool().mix(
            rate,
            frames,
            Box::new(ChildStream {
                plan: Arc::new(plan),
                rate,
                offline,
                preview: Mutex::default(),
                exact: Mutex::default(),
            }),
        );
        sources.insert(id, Arc::clone(&source));
        output.push((source, job));
    }
    Ok(output)
}

struct ChildStream {
    plan: Arc<MixPlan>,
    rate: u32,
    offline: bool,
    preview: Mutex<Option<(usize, Render)>>,
    exact: Mutex<Option<(usize, Render)>>,
}

impl SampleStream for ChildStream {
    fn read(&self, start: usize, frames: usize, exact: bool, cancel: &AtomicBool) -> Option<Block> {
        if frames == 0 || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let exact = exact || self.offline;
        let slot = if exact { &self.exact } else { &self.preview };
        let preroll = self.rate as usize;
        let first = if exact
            && (!self.plan.racks.is_empty() || self.plan.nodes.iter().any(|n| n.duck.is_some()))
        {
            0
        } else {
            start.saturating_sub(preroll)
        };
        let prior = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        let (mut at, mut run) = match prior {
            Some((at, run)) if (first..=start).contains(&at) => (at, run),
            _ => (
                first,
                Render::at_frame(Arc::clone(&self.plan), self.rate, true, exact, first),
            ),
        };
        let mut samples = vec![0.0; frames * 2];
        while at < start {
            let count = (start - at).min(frames);
            if !run.fill_until(&mut samples[..count * 2], cancel) {
                return None;
            }
            at += count;
        }
        if !run.fill_until(&mut samples, cancel) {
            return None;
        }
        let next = start + frames;
        if next < self.plan.total_frames {
            let old = slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .replace((next, run));
            drop(old);
        }
        Some(Block { samples, exact })
    }
}
