use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use lumit_render::mix::peaks::{MixPeaks, MixPeaksWriter};

use super::Loaded;

/// How long an edited mix is left alone before it is drawn again.
const SETTLE: Duration = Duration::from_millis(300);

struct Analysis {
    stamp: String,
    index: OnceLock<MixPeaks>,
    failed: AtomicBool,
    cancel: AtomicBool,
}

#[derive(Default)]
struct Demand {
    analysis: Option<Arc<Analysis>>,
    plan: Option<Loaded>,
    through: usize,
    running: bool,
    expected: Option<String>,
    edited: Option<Instant>,
}

static WORK: LazyLock<(Mutex<Demand>, Condvar)> = LazyLock::new(Default::default);

pub(crate) fn retain(expected: Option<String>) {
    let (state, wake) = &*WORK;
    if let Ok(mut state) = state.lock() {
        if state
            .analysis
            .as_ref()
            .is_some_and(|active| expected.as_ref() != Some(&active.stamp))
        {
            if let Some(active) = state.analysis.take() {
                active.cancel.store(true, Ordering::Release);
            }
            state.plan = None;
            state.through = 0;
            state.edited = expected.is_some().then(Instant::now);
        }
        state.expected = expected;
    }
    wake.notify_one();
}

pub(crate) fn peaks(
    stamp: String,
    loaded: Loaded,
    node: Option<u16>,
    start: f64,
    end: f64,
    buckets: usize,
) -> io::Result<Vec<f32>> {
    if buckets == 0 || !start.is_finite() || !end.is_finite() || end <= start {
        return Ok(Vec::new());
    }
    if loaded.plan.clips.is_empty() && loaded.plan.racks.is_empty() {
        return Ok(vec![0.0; buckets * 3]);
    }
    let rate = loaded.rate;
    let total = loaded.plan.total_frames;
    let through = ((end * f64::from(rate)).ceil() as usize).min(total);
    let (state, wake) = &*WORK;
    let mut state = state
        .lock()
        .map_err(|_| io::Error::other("master peak worker"))?;
    if state.expected.as_ref() != Some(&stamp) {
        return Ok(Vec::new());
    }
    let analysis = if let Some(analysis) = state.analysis.as_ref().filter(|a| a.stamp == stamp) {
        Arc::clone(analysis)
    } else {
        let analysis = Arc::new(Analysis {
            stamp,
            index: OnceLock::new(),
            failed: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
        });
        state.analysis = Some(Arc::clone(&analysis));
        state.plan = Some(loaded);
        state.through = 0;
        analysis
    };
    state.through = state.through.max(through);
    if !state.running {
        std::thread::Builder::new()
            .name("lumit-mix-peaks".into())
            .spawn(run)?;
        state.running = true;
    }
    drop(state);
    wake.notify_one();
    if analysis.failed.load(Ordering::Acquire) {
        return Err(io::Error::other("master peak cache unavailable"));
    }
    let Some(index) = analysis.index.get() else {
        return Ok(Vec::new());
    };
    index.read(node, start, end, buckets, rate, total)
}

type Ready = (MixPeaks, MixPeaksWriter);

fn run() {
    let mut previous: Option<Ready> = None;
    let (state, wake) = &*WORK;
    loop {
        let Ok(state) = state.lock() else { return };
        let Ok(mut demand) = wake.wait_while(state, |demand| {
            demand.plan.is_none() && (previous.is_none() || demand.expected.is_some())
        }) else {
            return;
        };
        let Some(plan) = demand.plan.take() else {
            drop(demand);
            previous = None;
            continue;
        };
        let Some(analysis) = demand.analysis.clone() else {
            continue;
        };
        drop(demand);
        match write(&analysis, plan, previous.take()) {
            Ok(writer) if writer.reusable() => {
                if let Ok(owned) = Arc::try_unwrap(analysis) {
                    previous = owned.index.into_inner().map(|index| (index, writer));
                }
            }
            Ok(_) => {}
            Err(_) => analysis.failed.store(true, Ordering::Release),
        }
    }
}

fn write(
    analysis: &Arc<Analysis>,
    plan: Loaded,
    previous: Option<Ready>,
) -> io::Result<MixPeaksWriter> {
    let buses: Vec<_> = plan
        .info
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.bus)
        .map(|(i, _)| i as u16)
        .collect();
    let (state, wake) = &*WORK;
    let current = |d: &Demand| {
        d.analysis
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, analysis))
    };
    let pause = |time: Duration| {
        let held = state.lock().map(|held| {
            let _ = wake.wait_timeout_while(held, time, |d| current(d));
        });
        held.map_err(|_| io::Error::other("master peak worker"))
    };
    let edited = state.lock().ok().and_then(|held| held.edited);
    if let Some(left) = edited.and_then(|at| SETTLE.checked_sub(at.elapsed())) {
        pause(left)?;
    }
    let (index, mut writer) = if let Some((index, writer)) = previous {
        writer.restart(index, &buses, plan.plan, plan.rate)?
    } else {
        let index = MixPeaks::new(buses)?;
        let writer = index.writer(plan.plan, plan.rate);
        (index, writer)
    };
    let index = analysis.index.get_or_init(|| index);
    loop {
        let held = state
            .lock()
            .map_err(|_| io::Error::other("master peak worker"))?;
        let held = wake
            .wait_while(held, |d| current(d) && writer.frames >= d.through)
            .map_err(|_| io::Error::other("master peak worker"))?;
        if !current(&held) {
            return Ok(writer);
        }
        let through = held.through;
        drop(held);
        let began = Instant::now();
        writer.step_until(index, through, &analysis.cancel)?;
        if super::lock().playing {
            pause(began.elapsed() * 2)?;
        }
    }
}
