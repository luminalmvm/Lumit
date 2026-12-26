use super::{forget, holds_doc, kick_prepare, lock, send, AudioState, Cmd};
use lumit_core::model::Document;
use lumit_core::time::FrameRate;
use std::sync::{Arc, Weak};
use uuid::Uuid;

pub(super) struct Pending {
    comp: Uuid,
    doc: Weak<Document>,
    cmd: Cmd,
}

impl Pending {
    pub(super) fn deliver(self, st: &AudioState, comp: Uuid, doc: &Arc<Document>) {
        if self.comp == comp
            && self.doc.as_ptr() == Arc::as_ptr(doc)
            && !st.playing
            && holds_doc(st, comp, doc)
        {
            send(st, self.cmd);
        }
    }
}

fn request(comp: Uuid, doc: Arc<Document>, command: impl FnOnce(FrameRate) -> Cmd) {
    let Some(rate) = doc.comp(comp).map(|c| c.frame_rate) else {
        return;
    };
    let mut st = lock();
    st.wanted_preview = None;
    st.scrub_held = None;
    if st.loaded_comp != Some(comp) {
        st.playing = false;
        if st.loaded_comp.is_some() {
            send(&st, Cmd::Unload);
            forget(&mut st);
        }
    }
    if st.playing {
        return;
    }
    let cmd = command(rate);
    if holds_doc(&st, comp, &doc) && (!st.worker_busy || st.polishing) {
        send(&st, cmd);
        return;
    }
    let seen = Arc::downgrade(&doc);
    if st
        .silent_mix
        .as_ref()
        .is_some_and(|(id, d)| *id == comp && d.ptr_eq(&seen))
    {
        return;
    }
    let preparing = match &st.pending_prepare {
        Some((id, d, _)) => *id == comp && Arc::ptr_eq(d, &doc),
        None => st.build.as_ref().is_some_and(|(id, d, cancelled)| {
            *id == comp && d.ptr_eq(&seen) && !cancelled.load(std::sync::atomic::Ordering::Relaxed)
        }),
    };
    st.scrub_held = Some(Pending {
        comp,
        doc: seen,
        cmd,
    });
    if !preparing {
        kick_prepare(&mut st, comp, doc);
    }
}

pub(crate) fn scrub(comp: Uuid, frame: u64, dragging: bool, doc: Arc<Document>) {
    request(comp, doc, |rate| Cmd::Scrub {
        frame,
        rate,
        dragging,
    });
}

pub(crate) fn end_drag() {
    let mut st = lock();
    if matches!(
        st.scrub_held.as_ref().map(|p| &p.cmd),
        Some(Cmd::Scrub { dragging: true, .. })
    ) {
        st.scrub_held = None;
    }
    send(&st, Cmd::EndScrub);
}

pub(super) fn samples(frame: u64, rate: FrameRate, hz: u32) -> Option<std::ops::Range<usize>> {
    let audio = FrameRate::new(hz, 1).ok()?;
    let boundary = |n| {
        let t = rate.time_of_frame(n).ok()?;
        usize::try_from(audio.nearest_frame_at(t)).ok()
    };
    let n = i64::try_from(frame).ok()?;
    Some(boundary(n)?..boundary(n.checked_add(1)?)?)
}

pub(crate) fn shuttle(
    comp: Uuid,
    doc: Arc<Document>,
    at: f64,
    percent: i32,
    mode: lumit_audio::shuttle::Mode,
) {
    request(comp, doc, |_| Cmd::Shuttle {
        at,
        percent,
        mode,
        requested: web_time::Instant::now(),
    });
}

pub(crate) fn stop_shuttle() {
    let mut st = lock();
    if matches!(
        st.scrub_held.as_ref().map(|p| &p.cmd),
        Some(Cmd::Shuttle { .. })
    ) {
        st.scrub_held = None;
    }
    send(&st, Cmd::StopShuttle);
}
