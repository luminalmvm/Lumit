use std::collections::HashSet;

use lumit_core::model::{Document, LayerKind, ProjectItem};

pub(super) fn repair(doc: &mut Document) {
    for item in &mut doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let mut reserved = HashSet::new();
        let mut duplicate = false;
        for layer in &comp.layers {
            if let LayerKind::Sequence { clips } = &layer.kind {
                for clip in clips {
                    duplicate |= !reserved.insert(clip.id);
                }
            }
        }
        if !duplicate {
            continue;
        }
        let comp = std::sync::Arc::make_mut(comp);
        let mut seen = HashSet::new();
        for sound in [false, true] {
            for layer in comp.layers.iter_mut().filter(|l| l.audio_only == sound) {
                let LayerKind::Sequence { clips } = &mut layer.kind else {
                    continue;
                };
                for clip in clips {
                    if seen.insert(clip.id) {
                        continue;
                    }
                    let mut input = blake3::Hasher::new();
                    input.update(comp.id.as_bytes());
                    input.update(layer.id.as_bytes());
                    input.update(clip.id.as_bytes());
                    loop {
                        let hash = input.finalize();
                        let mut bytes = [0; 16];
                        bytes.copy_from_slice(&hash.as_bytes()[..16]);
                        let id = uuid::Builder::from_custom_bytes(bytes).into_uuid();
                        if reserved.insert(id) {
                            clip.id = id;
                            break;
                        }
                        input.update(hash.as_bytes());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{stress_document, StressParams};
    use lumit_core::sequence::{Clip, ClipSource};
    use lumit_core::time::Rational;
    use uuid::Uuid;

    #[test]
    fn legacy_detached_sound_keeps_a_distinct_id_on_every_open(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = stress_document(&StressParams::TINY);
        let comp = doc
            .items
            .iter_mut()
            .find_map(|i| match i {
                ProjectItem::Composition(c) if c.layers.len() >= 2 => Some(c),
                _ => None,
            })
            .ok_or("missing fixture")?;
        let clip = Clip::new(
            ClipSource::Footage(Uuid::now_v7()),
            Rational::ZERO,
            Rational::ONE,
            Rational::ZERO,
            Rational::ONE,
        );
        let kind = LayerKind::Sequence {
            clips: vec![clip.clone()].into(),
        };
        let comp = std::sync::Arc::make_mut(comp);
        comp.layers[0].kind = kind.clone();
        comp.layers[0].audio_only = true;
        comp.layers[1].kind = kind;
        comp.layers[1].audio_only = false;
        let comp_id = comp.id;
        let mut again = doc.clone();
        crate::forward_migrate(&mut doc)?;
        crate::forward_migrate(&mut again)?;
        assert_eq!(doc, again);
        repair(&mut again);
        assert_eq!(doc, again);
        let rows = &doc.comp(comp_id).ok_or("missing composition")?.layers;
        let LayerKind::Sequence { clips: sound } = &rows[0].kind else {
            return Err("missing sound".into());
        };
        let LayerKind::Sequence { clips: picture } = &rows[1].kind else {
            return Err("missing picture".into());
        };
        assert_eq!(picture.as_slice(), std::slice::from_ref(&clip));
        assert_ne!(sound[0].id, clip.id);
        let mut restored = sound[0].clone();
        restored.id = clip.id;
        assert_eq!(restored, clip);
        Ok(())
    }
}
