use super::signature::{desk_signature, jobs_signature};
use super::{
    automation, clear_sidechain_monitor, engine, ensure_device, forget, lock, master_peaks,
    mix_peaks, rack_stamp, send, sidechain_route, AudioState, Cmd, Loaded,
};
use lumit_core::model::{Composition, Document};
use lumit_render::mix::graph::{build_graph, GraphPrev};
use lumit_render::mix::jobs::AudioJob;
use lumit_render::mix::rack_preview::RackPreview;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use uuid::Uuid;

/// The prepare worker: build and install one comp's mix, then drain the
/// mailbox. Never holds the audio lock across a probe, decode, or mix.
pub(super) fn run(comp: Uuid, doc: Arc<Document>, seq: u64, cancel: Arc<AtomicBool>) {
    prepare_with(comp, doc, seq, cancel, prepare_once)
}

pub(super) fn prepare_with(
    mut comp: Uuid,
    mut doc: Arc<Document>,
    mut seq: u64,
    mut cancel: Arc<AtomicBool>,
    once: engine::Prepare,
) {
    let mut exact = false;
    loop {
        lumit_audio::hurry_this_thread(!exact);
        let rough = engine::kept_alive(|| once(comp, &doc, seq, exact, &cancel))
            | lumit_media::sequence::stamps_moved();
        let next = {
            let mut st = lock();
            st.polishing = false;
            st.build = None;
            match st.pending_prepare.take() {
                Some(next) => {
                    cancel = starting(&mut st, next.0, &next.1);
                    Some((next, false))
                }
                None => {
                    st.worker_busy = rough && !exact;
                    st.polishing = st.worker_busy;
                    if let Some(scrub) = st.scrub_held.take() {
                        scrub.deliver(&st, comp, &doc);
                    }
                    if let Some(at) = st.start_held.take() {
                        if st.loaded_comp == Some(comp) && st.playing {
                            send(&st, Cmd::Start(at, st.looping));
                            automation::start_pass(&mut st, at, None);
                        }
                    }
                    st.polishing.then(|| {
                        cancel = starting(&mut st, comp, &doc);
                        ((comp, Arc::clone(&doc), seq), true)
                    })
                }
            }
        };
        match next {
            Some(((next_comp, next_doc, next_seq), polish)) => {
                comp = next_comp;
                doc = next_doc;
                seq = next_seq;
                exact = polish;
            }
            None => break,
        }
    }
}

fn queue_analysis(st: &mut AudioState, work: lumit_render::mix::analysis::ClipAnalysisWork) {
    if work.is_empty() {
        st.pending_analysis = None;
    } else if st.analysis_busy {
        st.pending_analysis = Some(work);
    } else {
        st.analysis_busy = true;
        engine::spawn(move || {
            let mut work = work;
            loop {
                work.run(None);
                let mut st = lock();
                if let Some(next) = st.pending_analysis.take() {
                    work = next;
                } else {
                    st.analysis_busy = false;
                    break;
                }
            }
        });
    }
}

/// One prepare pass for `comp`: jobs → signature gate → the desk → install
/// (swap when the same comp is already loaded, else load with the pending
/// start + transport intent). `seq` is the edit count the request was made
/// at: a fader held until its edit's mix lands is let go here.
fn prepare_once(
    comp: Uuid,
    doc: &Arc<Document>,
    seq: u64,
    exact: bool,
    cancel: &AtomicBool,
) -> bool {
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Acquire);
    if cancelled() {
        return false;
    }
    let extra = lumit_render::voice::stamp() ^ rack_stamp().rotate_left(7);
    {
        let mut st = lock();
        if !exact && st.loaded_extra == extra && super::holds_doc(&st, comp, doc) {
            if let Some(loaded) = st.loaded_plan.as_ref() {
                loaded.effect_preview.landed(seq);
            }
            automation::landed(&mut st, seq);
            return st.loaded_rough;
        }
    }
    let Some(c) = doc.comp(comp) else {
        let mut st = lock();
        if cancelled() {
            return false;
        }
        if st.loaded_comp == Some(comp) {
            send(&st, Cmd::Unload);
            forget(&mut st);
            st.bakes.clear_clip_analysis();
        }
        return false;
    };
    let duration_s = c.duration.0.to_f64();

    // The jobs walk probes files, so it runs with the builder taken OUT of the
    // state — the lock is never held across disk work. One worker at a time
    // (worker_busy), so nothing else misses the builder meanwhile.
    let mut builder = {
        let mut st = lock();
        std::mem::take(&mut st.jobs)
    };
    let jobs = lumit_media::sequence::stamps_held(!exact, || builder.audio_jobs(doc, c));
    {
        let mut st = lock();
        st.jobs = builder;
        if cancelled() {
            return false;
        }
    }

    if jobs.is_empty() {
        // A silent comp: unload its mix if we held one (Dart falls back to
        // the wall clock, exactly as egui's AudioSync::Silence path does).
        let mut st = lock();
        if cancelled() {
            return false;
        }
        if st.loaded_comp == Some(comp) {
            send(&st, Cmd::Unload);
            forget(&mut st);
            st.bakes.clear_clip_analysis();
        }
        st.silent_mix = Some((comp, Arc::downgrade(doc)));
        return false;
    }
    let sig = jobs_signature(&jobs, duration_s, c.master_volume_db)
        ^ desk_signature(c, &jobs).rotate_left(1)
        ^ lumit_render::voice::stamp();
    {
        let mut st = lock();
        if cancelled() {
            return false;
        }
        if !exact
            && st.loaded_comp == Some(comp)
            && st.loaded_sig == Some(sig)
            && st.loaded_extra == extra
        {
            // This exact mix is already playing — a no-op, and the plan in
            // the engine already sounds as this document does. What it does
            // not hear (an automation mode) is read from this document now.
            if let Some(loaded) = st.loaded_plan.as_mut() {
                loaded.doc = Some(Arc::clone(doc));
                loaded.effect_preview.landed(seq);
            }
            automation::landed(&mut st, seq);
            return st.loaded_rough;
        }
    }

    // Resolve the device (first use builds the engine; may block this worker
    // briefly — never a caller).
    let Some((tx, rate, generation)) = ensure_device() else {
        prepare_unheard(c, doc, jobs, sig, cancel);
        return false;
    };

    // The plan names its files and decodes none of them: the engine reads
    // the blocks near the playhead as it plays. Racks that need a bake are
    // run here if the last build did not already run them. The bakes are
    // taken out of the state for it, as the jobs builder was, and the plan it
    // replaces is lent so its racks run on and its held faders stay held.
    let (mut bakes, prev, soon) = {
        let mut st = lock();
        if cancelled() {
            return false;
        }
        let prev = st
            .loaded_plan
            .clone()
            .filter(|l| st.loaded_comp == Some(comp) && l.rate == rate);
        let soon = st
            .start_held
            .or(st.pending_start)
            .or_else(|| super::heard(&st).map(|h| h.0))
            .unwrap_or_default();
        (std::mem::take(&mut st.bakes), prev, soon)
    };
    let effect_preview = prev.as_ref().map_or_else(
        || Arc::new(RackPreview::default()),
        |loaded| Arc::clone(&loaded.effect_preview),
    );
    bakes.set_preview(Arc::clone(&effect_preview));
    bakes.soon = (!exact).then_some((soon * f64::from(rate)) as i64);
    bakes.stand_ins = false;
    bakes.stamped(rack_stamp());
    bakes.defer_clip_analysis(true);
    let pool = lumit_audio::stream::pool();
    let built = build_graph(
        doc,
        c,
        jobs,
        &|job| Some(pool.source(&job.sound, rate)),
        rate,
        duration_s,
        &mut bakes,
        prev.as_ref().map(|p| GraphPrev {
            plan: &p.plan,
            info: &p.info,
        }),
        false,
        cancel,
        None,
    );
    let Ok((plan, info)) = built else {
        // A newer mix is on its way: nothing is swapped and the plan playing
        // plays on.
        let mut st = lock();
        st.bakes = bakes;
        return false;
    };
    let rough = bakes.stand_ins;
    let plan = Arc::new(plan);
    // A mix about to start somewhere has that place decoded before it is
    // handed over, so it starts with its sound. This worker may wait; the
    // audio thread it hands to may not.
    let pending = {
        let mut st = lock();
        if cancelled() {
            st.bakes = bakes;
            return false;
        }
        let prime = st.prime_at.take_if(|(id, _)| *id == comp);
        st.start_held
            .or(st.pending_start)
            .or_else(|| prime.map(|(_, at)| at))
    };
    if let Some(start) = pending {
        let from = (start * f64::from(rate)) as usize;
        plan.warm(from, from.saturating_add(rate as usize));
    }

    // Install: swap keeps the clock and play state (the instant-edit
    // contract); a fresh load applies the pending start and transport intent.
    let analysis = bakes.take_clip_analysis();
    let mut st = lock();
    // Unless the output device changed while this mix was being built. `tx`
    // then speaks to an engine that is being closed, and recording the comp as
    // loaded would leave the transport thinking it can hear something it
    // cannot. Drop the work; the next prepare opens the new device.
    if cancelled() || st.device_gen != generation || (exact && st.loaded_comp != Some(comp)) {
        st.bakes = bakes;
        return false;
    }
    st.bakes = bakes;
    let loaded = Loaded {
        plan: Arc::clone(&plan),
        rate,
        info: Arc::new(info),
        effect_preview,
        doc: Some(Arc::clone(doc)),
    };
    if st.pending_prepare.is_none()
        && st.sidechain_monitor.is_some_and(|(of, monitor)| {
            of == comp && sidechain_route(c, Uuid::from_u128(monitor.effect)).is_none()
        })
    {
        clear_sidechain_monitor(&mut st);
    }
    if st.loaded_comp == Some(comp) {
        // Held faders carry over here, where the plan is installed, so one
        // let go while the build ran is not left held on the new plan.
        if let Some(old) = &st.loaded_plan {
            plan.seed_live(&old.plan);
        }
        st.loaded_sig = Some(sig);
        automation::landed(&mut st, seq);
        let _ = tx.send(Cmd::Swap {
            plan,
            preview: Arc::clone(&loaded.effect_preview),
            seq,
        });
        st.loaded_plan = Some(loaded);
    } else {
        if st.loaded_comp.is_some() {
            let monitor = st.sidechain_monitor.filter(|(of, _)| *of == comp);
            forget(&mut st);
            st.sidechain_monitor = monitor;
        }
        let start = st.pending_start.take();
        let _ = tx.send(Cmd::Load {
            looping: st.looping,
            plan,
            start,
            play: st.playing,
        });
        if let Some((_, monitor)) = st.sidechain_monitor.filter(|(of, _)| *of == comp) {
            let _ = tx.send(Cmd::ListenSidechain(Some(monitor)));
        }
        st.loaded_comp = Some(comp);
        st.loaded_sig = Some(sig);
        st.loaded_plan = Some(loaded);
        if st.playing {
            automation::start_pass(&mut st, start.unwrap_or(0.0), None);
        }
    }
    st.unheard = None;
    st.loaded_extra = extra;
    st.loaded_rough = rough;
    master_peaks::retain(Some(mix_peaks::stamp(comp, sig, rate)));
    queue_analysis(&mut st, analysis);
    rough
}

pub(super) fn prepare_unheard(
    comp: &Composition,
    doc: &Arc<Document>,
    jobs: Vec<AudioJob>,
    sig: u64,
    cancel: &AtomicBool,
) {
    const RATE: u32 = 48_000;
    let mut bakes = {
        let mut st = lock();
        if let Some((of, held, mix)) = st.unheard.as_mut() {
            if *of == comp.id && *held == sig {
                mix.doc = Some(Arc::clone(doc));
                return;
            }
        }
        std::mem::take(&mut st.bakes)
    };
    let effect_preview = Arc::new(RackPreview::default());
    bakes.set_preview(Arc::clone(&effect_preview));
    bakes.soon = None;
    bakes.stand_ins = false;
    bakes.stamped(rack_stamp());
    bakes.defer_clip_analysis(true);
    let pool = lumit_audio::stream::pool();
    let built = build_graph(
        doc,
        comp,
        jobs,
        &|job| Some(pool.source(&job.sound, RATE)),
        RATE,
        comp.duration.0.to_f64(),
        &mut bakes,
        None,
        false,
        cancel,
        None,
    );
    let analysis = bakes.take_clip_analysis();
    let mut st = lock();
    st.bakes = bakes;
    let Ok((plan, info)) = built else { return };
    if cancel.load(std::sync::atomic::Ordering::Acquire)
        || matches!(st.device, super::Device::Ready { .. })
    {
        return;
    }
    st.unheard = Some((
        comp.id,
        sig,
        Loaded {
            plan: Arc::new(plan),
            rate: RATE,
            info: Arc::new(info),
            effect_preview,
            doc: Some(Arc::clone(doc)),
        },
    ));
    master_peaks::retain(Some(mix_peaks::stamp(comp.id, sig, RATE)));
    queue_analysis(&mut st, analysis);
}

pub(super) fn starting(
    st: &mut super::AudioState,
    comp: Uuid,
    doc: &Arc<Document>,
) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    st.build = Some((comp, Arc::downgrade(doc), cancel.clone()));
    cancel
}

pub(crate) fn close(id: Uuid) {
    let mut st = lock();
    let belongs = |doc: &std::sync::Weak<Document>| doc.upgrade().is_some_and(|doc| doc.id == id);
    let queued = st
        .pending_prepare
        .as_ref()
        .is_some_and(|(_, doc, _)| doc.id == id);
    let building = st.build.as_ref().is_some_and(|(_, doc, _)| belongs(doc));
    let loaded = st
        .loaded_plan
        .as_ref()
        .and_then(|l| l.doc.as_ref())
        .is_some_and(|doc| doc.id == id);
    if queued {
        st.pending_prepare = None
    }
    if building {
        super::stop_build(&st)
    }
    if st.silent_mix.as_ref().is_some_and(|(_, doc)| belongs(doc)) {
        st.silent_mix = None
    }
    if st
        .unheard
        .as_ref()
        .and_then(|(_, _, mix)| mix.doc.as_ref())
        .is_some_and(|doc| doc.id == id)
    {
        st.unheard = None;
        master_peaks::retain(None);
    }
    if (loaded || queued || building)
        && st.pending_prepare.is_none()
        && (building || st.build.is_none())
    {
        st.playing = false;
        st.prime_at = None;
        st.pending_start = None;
        st.scrub_held = None;
    }
    if loaded {
        send(&st, Cmd::Unload);
        forget(&mut st);
        st.bakes.clear_clip_analysis();
    }
    drop(st);
    lumit_audio::stream::pool().release_readers();
}
