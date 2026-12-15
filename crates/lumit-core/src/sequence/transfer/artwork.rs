use super::Clock;
use crate::anim::{remapped, Property};
use crate::model::TextDocument;
use crate::shape::animation::Visitor;
use crate::shape::modifier::ShapeEntry;

impl Visitor for Clock {
    fn property(self, p: &mut Property) -> Option<()> {
        Clock::property(self, p)
    }
    fn paths(self, keys: &mut [crate::mask::PathKeyframe]) -> Option<()> {
        Clock::paths(self, keys)
    }
}

impl Clock {
    pub(super) fn paths(self, keys: &mut [crate::mask::PathKeyframe]) -> Option<()> {
        for key in keys {
            key.time = self.map(key.time)?;
        }
        Some(())
    }

    pub(super) fn text(self, document: &mut TextDocument) -> Option<()> {
        if document.expression.is_some() {
            return None;
        }
        self.property(&mut document.path_offset)?;
        if let Some(keys) = &mut document.keys {
            self.property(&mut keys.index)?;
        }
        if let Some(number) = &mut document.number {
            self.property(&mut number.value)?;
        }
        if let Some(captions) = &mut document.captions {
            let captions = std::sync::Arc::make_mut(captions);
            for cue in &mut captions.cues {
                if captions.source.is_some() && cue.item.is_some() {
                    continue;
                }
                cue.start = self.duration(cue.start)?;
                cue.end = self.duration(cue.end)?;
                for word in &mut cue.words {
                    word.start = self.duration(word.start)?;
                    word.end = self.duration(word.end)?;
                }
            }
        }
        let scale = self.scale.to_f64();
        for a in &mut document.animators {
            self.properties(crate::preset_parts::animator_rows(a))?;
            a.follow_offset *= scale;
            for s in std::iter::once(&mut a.selector).chain(&mut a.selectors) {
                s.delay.animation = remapped(&s.delay.animation, scale, 0.0)?;
                for p in [&mut s.wiggles, &mut s.bounce_frequency, &mut s.bounce_decay] {
                    p.animation = remapped(&p.animation, scale.recip(), 0.0)?;
                }
            }
        }
        Some(())
    }

    pub(super) fn shapes(self, entries: &mut [ShapeEntry]) -> Option<()> {
        self.visit(entries)
    }
}
