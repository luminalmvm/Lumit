//! How a committed op reaches the journal and the interface.

use std::sync::atomic::{AtomicU32, Ordering};

use lumit_core::fx::effects::particulate::converted;
use lumit_core::model::{Document, EffectInstance};
use lumit_core::store::DocumentChange;
use lumit_render::profile::viewer as frame_trace;
use uuid::Uuid;

use super::{LumitBridgeState, ScopedChange, SharedJournal, STREAMS};
use crate::api::{
    composition::CompositionReference, layer::LayerReference, project::ProjectReference,
    project_item::ItemReference,
};

impl LumitBridgeState {
    /// Turn a committed op into the narrowest scope Dart can rebuild from.
    ///
    /// This runs inside `DocumentStore`'s observer, which returns nothing, so
    /// there is no caller to hand an error to. It therefore cannot fail: the
    /// scope comes from matching the `Op` enum, so a new variant is a compile
    /// error here rather than a silently unscoped change at runtime.
    pub(super) fn handle_change_callback(
        document_change: DocumentChange,
        project_id: Uuid,
        journal: &SharedJournal,
    ) {
        let started = frame_trace::enabled().then(std::time::Instant::now);
        #[cfg(feature = "media")]
        crate::audio::revised(&document_change.doc);

        let (comp, layer, items) = document_change.op.scope();
        let touched = (items && document_change.local)
            .then(|| touched_items(&document_change.op))
            .flatten();
        // What this machine has and wants of a shared project's footage is
        // looked at again, on that project's own thread: a clip placed in
        // a composition is one it now wants a stand-in of.
        crate::footage::Carrier::changed(project_id);
        crate::brought_back::changed(project_id, &document_change);

        // **Nothing is invalidated here, and that is the point.** This
        // used to drop every held frame of every composition on every committed
        // op, because frames were filed by position: the edit did not change any
        // frame's *name*, so the only safe answer was to throw them all away.
        // The cost was paid on edits that cannot change a pixel — a rename, a
        // work-area nudge, a solo toggle, sound added to a layer — and the cache
        // bar went blank with each one.
        //
        // Frames are now filed under a hash of what is in them (docs/06 §5.2),
        // so an edit renames exactly the frames it changed and every other frame
        // stays addressable. An undo asks for the names it asked for before and
        // finds them still held. There is no invalidation step left to get right.

        // A transcript's change names the footage item it belongs to, so a
        // panel showing that item's words knows to read them again.
        let transcript = match &document_change.op {
            lumit_core::ops::Op::EditTranscript { item, .. } => Some(ItemReference::Footage(
                crate::api::footage::FootageReference::new(project_id, *item),
            )),
            _ => None,
        };
        // Journal first, then tell the interface. The line is written on the
        // journal's own thread, in order, a moment after the commit; a save,
        // a close and a quit wait for it.
        journal.clear_poison();
        if let Ok(journal) = journal.lock() {
            if let Some(journal) = journal.as_ref() {
                // A journal that cannot be written is not worth taking the
                // editor down for — the work is still in the document, and the
                // next save writes it properly.
                journal.append_later(document_change.op);
                if let Some(at) = started {
                    frame_trace::mark("journal_queue", 0, 0, at.elapsed().as_micros() as u64);
                }
            }
        }
        let change = ScopedChange {
            project: ProjectReference::new(project_id),
            item: transcript.or_else(|| {
                comp.map(|c| ItemReference::Composition(CompositionReference::new(project_id, c)))
            }),
            layer: comp
                .zip(layer)
                .map(|(c, l)| LayerReference::new(project_id, c, l)),
            items,
            touched,
            local: document_change.local,
            converted: taken(),
            autosave_failed: crate::autosave::unwritten(project_id),
        };

        STREAMS.clear_poison();
        let stream = match STREAMS.read() {
            Ok(streams) => streams.get(&project_id).cloned(),
            Err(_) => {
                note!("Stream registry poisoned; dropping change for {project_id}");
                return;
            }
        };
        if let Some(stream) = stream {
            _ = stream.add(change);
        }
    }
}

static CONVERTED: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

fn add(tally: &[u32]) {
    for (sum, n) in CONVERTED.iter().zip(tally) {
        sum.fetch_add(*n, Ordering::Relaxed);
    }
}

fn taken() -> Option<Vec<u32>> {
    let tally: Vec<u32> = CONVERTED
        .iter()
        .map(|n| n.swap(0, Ordering::Relaxed))
        .collect();
    tally.first().is_some_and(|n| *n > 0).then_some(tally)
}

pub(crate) fn count_converted(
    effects: &mut [EffectInstance],
    migrate: impl FnOnce(&mut [EffectInstance]),
) {
    add(&converted::counted(effects, migrate));
}

pub(crate) fn note_converted(doc: &mut Document) {
    add(&converted::take_note(doc));
}

fn touched_items(op: &lumit_core::ops::Op) -> Option<Vec<uuid::Uuid>> {
    use lumit_core::ops::Op;
    match op {
        Op::AddItem { item, .. } => Some(vec![item.id()]),
        Op::RemoveItem { id }
        | Op::RenameItem { id, .. }
        | Op::SetItemLabel { id, .. }
        | Op::SetItemComment { id, .. }
        | Op::SetFootageTrim { id, .. }
        | Op::SetFootageMarkers { id, .. }
        | Op::SetMediaRef { id, .. }
        | Op::SetSequenceRate { id, .. }
        | Op::SetItemProxy { id, .. }
        | Op::SetItemUseProxy { id, .. }
        | Op::SetFootageColourSpace { id, .. }
        | Op::SetFootageInterpretation { id, .. } => Some(vec![*id]),
        Op::SetSolidDef { def, .. } => Some(vec![*def]),
        Op::SetCompSettings { comp, .. }
        | Op::SetCompStart { comp, .. }
        | Op::SetCompMulticam { comp, .. }
        | Op::SetCompTemplate { comp, .. }
        | Op::SetCompTemplateData { comp, .. }
        | Op::TrimCompToWorkArea { comp }
        | Op::CropCompToRegion { comp, .. } => Some(vec![*comp]),
        Op::SetAutoPack { .. }
        | Op::SetFolderChildren { .. }
        | Op::SetAutoFolder { .. }
        | Op::SetCacheLocation { .. }
        | Op::SetAntiAliasing { .. }
        | Op::SetGraphRoom { .. }
        | Op::SetProjectSwatches { .. }
        | Op::SetProjectPalettes { .. } => Some(Vec::new()),
        Op::Batch { ops } => {
            let mut touched = Vec::new();
            for op in ops {
                match op.scope() {
                    (_, _, true) => touched.extend(touched_items(op)?),
                    (comp, ..) => touched.extend(comp),
                }
            }
            touched.sort_unstable();
            touched.dedup();
            Some(touched)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumit_core::ops::Op;

    #[test]
    fn an_edit_that_also_changes_a_composition_names_it() {
        let [id, comp, layer] = [1, 2, 3].map(Uuid::from_u128);
        let ops = vec![Op::RemoveItem { id }, Op::RemoveLayer { comp, layer }];
        assert_eq!(touched_items(&Op::Batch { ops }), Some(vec![id, comp]));
    }
}
