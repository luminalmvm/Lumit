use super::*;
use crate::api::composition::{ranges::clock_of, BridgeCompClock};

fn carried(spec: &mut BridgeExportSpec, was: BridgeCompClock, now: BridgeCompClock) {
    let back = now.trimmed - was.trimmed;
    if back == 0 && now.frames >= was.frames {
        return;
    }
    let own = spec.also.iter_mut().filter_map(|also| also.spec.as_mut());
    let mut ranges: Vec<_> = own
        .map(|spec| (&mut spec.range_start_frame, &mut spec.range_end_frame))
        .collect();
    ranges.push((&mut spec.range_start_frame, &mut spec.range_end_frame));
    for (start, end) in ranges {
        if *start >= 0 && *end > *start {
            let most = if *end <= was.frames {
                now.frames.max(1)
            } else {
                i64::MAX
            };
            *start = (*start - back).clamp(0, most - 1);
            *end = (*end - back).clamp(*start + 1, most);
        }
    }
}

pub(crate) fn has_edits(
    id: u32,
    comp: Uuid,
    doc: &std::sync::Arc<lumit_core::model::Document>,
) -> bool {
    let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    guard.queue.iter().any(|item| item.id == id && item.comp == comp &&
        matches!(&item.source,Source::Document(before) if before.id == doc.id && !std::sync::Arc::ptr_eq(before,doc)))
}

pub(crate) fn update_snapshot(
    id: u32,
    comp: Uuid,
    doc: std::sync::Arc<lumit_core::model::Document>,
    restart: bool,
) -> bool {
    let Some(source) = doc.comp(comp) else {
        return false;
    };
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    let Some(index) = guard.queue.iter().position(|item| item.id == id) else {
        return false;
    };
    let item = &guard.queue[index];
    let Source::Document(previous) = &item.source else {
        return false;
    };
    if previous.id != doc.id
        || item.comp != comp
        || item.group.is_some()
        || !item.version.is_empty()
    {
        return false;
    }
    let mut spec = item.spec.clone();
    if let Some(was) = previous.comp(comp).map(clock_of) {
        carried(&mut spec, was, clock_of(source));
    }
    match item.state {
        ItemState::Waiting if !restart => {}
        #[cfg(not(target_arch = "wasm32"))]
        ItemState::Running
            if spec == item.spec
                && guard.current == Some(id)
                && item.paused
                && super::super::export_format(&item.spec.codec)
                    .is_ok_and(|format| format.resumable()) =>
        {
            let Some(handle) = &guard.handle else {
                return false;
            };
            if restart {
                if !handle.restart_with(doc.clone()) {
                    return false;
                }
            } else if std::sync::Arc::ptr_eq(previous, &doc) {
                handle.hold(false);
            } else if !handle.resume_with(doc.clone(), Some(crate::framecache::disk::free_bytes)) {
                return false;
            }
            guard.queue[index].paused = false;
        }
        _ => return false,
    }
    let item = &mut guard.queue[index];
    #[cfg(not(target_arch = "wasm32"))]
    if !matches!(&item.source, Source::Document(was) if std::sync::Arc::ptr_eq(was, &doc)) {
        item.tries.folders.clear();
    }
    item.spec = spec;
    item.comp_name.clone_from(&source.name);
    item.source = Source::Document(doc);
    item.facts = facts::Facts::default();
    item.kept = None;
    changed();
    true
}

pub(crate) fn relinked(relink: Uuid, ops: Option<&crate::relink::Edits<'_>>) {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    let mut waited = false;
    let mut last = None;
    for item in &mut guard.queue {
        let before = item.relinks.len();
        item.relinks.retain(|id| *id != relink);
        if item.relinks.len() == before {
            continue;
        }
        waited = true;
        let (Source::Document(doc), Some(ops)) = (&mut item.source, ops) else {
            continue;
        };
        #[cfg(not(target_arch = "wasm32"))]
        item.tries.folders.clear();
        let was = doc.clone();
        match &last {
            Some((of, new)) if std::sync::Arc::ptr_eq(of, &was) => {
                item.facts = facts::Facts::default();
                *doc = std::sync::Arc::clone(new)
            }
            _ => {
                if let Ok(new) = versioned(&was, &ops(&was)) {
                    item.facts = facts::Facts::default();
                    *doc = new.clone();
                    last = Some((was, new));
                }
            }
        }
    }
    if waited {
        pump(&mut guard);
    }
}

pub(crate) fn keep_analyses(closing: impl Fn(Uuid) -> bool) {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    for item in &mut guard.queue {
        if let (ItemState::Waiting, Source::Document(doc), None) =
            (&item.state, &item.source, &item.kept)
        {
            if closing(doc.id) {
                item.kept = Some(ExportAnalyses::new(doc));
            }
        }
    }
}
