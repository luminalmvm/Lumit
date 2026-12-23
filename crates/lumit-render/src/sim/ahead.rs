use std::sync::Arc;

use lumit_core::model::Document;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::maps::Map;
use super::phys::Walked;
use super::{with_store, Source, KEEP_EVERY};

const NOTES: usize = 8;

pub(super) struct Note {
    doc: Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    clone: (u32, u32),
    name: [u8; 32],
    map: Option<Map>,
    to: i64,
    end: i64,
}

pub(super) fn note(ctx: &GpuContext, src: &Source<'_>, walked: &Walked, frame: i64) {
    let end = super::bake::frames_shown(src).1;
    let _ = with_store(ctx, |s| {
        let notes = &mut s.phys.ahead;
        let at = notes
            .iter()
            .position(|n| n.effect == src.inst.id && n.clone == src.clone);
        let same = at
            .map(|at| notes.remove(at))
            .filter(|n| n.name == walked.name);
        let (map, to) = same.map_or_else(|| (walked.map.clone(), frame), |n| (n.map, n.to));
        notes.insert(
            0,
            Note {
                doc: Arc::clone(src.doc),
                comp: src.comp.id,
                layer: src.layer.id,
                effect: src.inst.id,
                clone: src.clone,
                name: walked.name,
                map,
                to: to.max(frame),
                end,
            },
        );
        notes.truncate(NOTES);
    });
}

pub fn read_ahead(ctx: &GpuContext) -> bool {
    super::phys::let_go(ctx);
    super::phys_air::let_go(ctx);
    let counting = super::alive::landing(ctx);
    if !matches!(ctx.vram_pressure(), lumit_budget::Pressure::Easy) {
        return counting;
    }
    let spilling = super::phys_kept::spill_one(ctx) | super::phys_air::spill_one(ctx);
    let picked = with_store(ctx, |s| {
        let notes = &mut s.phys.ahead;
        let first = notes.first()?;
        let (doc, comp) = (Arc::clone(&first.doc), first.comp);
        let at = notes
            .iter()
            .position(|n| Arc::ptr_eq(&n.doc, &doc) && n.comp == comp && n.to < n.end)?;
        Some((at, notes.remove(at)))
    })
    .flatten();
    let Some((at, mut note)) = picked else {
        return spilling | counting;
    };
    let target = ((note.to.div_euclid(KEEP_EVERY) + 1) * KEEP_EVERY).min(note.end);
    let reached = Source::find(&note.doc, note.comp, note.layer, note.effect, note.clone)
        .and_then(|src| super::phys::walk_with(ctx, &src, target, note.map.clone()))
        .is_some();
    if reached {
        note.to = target;
    } else if !crate::cancel::requested() {
        note.to = note.end;
    }
    let _ = crate::cancel::drawn_short();
    let _ = with_store(ctx, |s| {
        let at = at.min(s.phys.ahead.len());
        s.phys.ahead.insert(at, note);
        s.phys.ahead.truncate(NOTES);
    });
    true
}
