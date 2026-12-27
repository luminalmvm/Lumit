use super::{cues, Cue, Limits};
use crate::time::Rational;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
pub struct Visibility {
    pub start: Option<Rational>,
    pub end: Option<Rational>,
}

fn speech(cue: &Cue) -> Option<(Rational, Rational)> {
    let a = cue.words.first()?;
    let b = cue.words.last()?;
    (a.start < a.end && b.start < b.end && !cue.extra.contains_key("untimed"))
        .then_some((a.start, b.end))
}

impl Visibility {
    pub fn read(cue: &Cue) -> Self {
        if let Some(v) = cue
            .extra
            .get("visibility")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
        {
            return v;
        }
        let mut edges = Self::default();
        if cue.extra.contains_key("display_span") {
            if let Some((a, b)) = speech(cue) {
                edges.start = cue.start.checked_sub(a).ok();
                edges.end = cue.end.checked_sub(b).ok();
            }
        }
        edges
    }

    pub fn store(&self, cue: &mut Cue) {
        cue.extra.remove("display_span");
        if self.start.is_some() || self.end.is_some() {
            cue.extra
                .insert("visibility".into(), serde_json::json!(self));
        } else {
            cue.extra.remove("visibility");
        }
    }

    pub fn place(&self, cue: &mut Cue, limits: &Limits, next: Option<Rational>) {
        let Some((a, b)) = speech(cue) else { return };
        cue.start = a;
        cue.end = self
            .end
            .and_then(|v| b.checked_add(v).ok())
            .unwrap_or_else(|| cues::reading_end(cue, b, limits, next));
        cue.start = self
            .start
            .and_then(|v| a.checked_add(v).ok())
            .unwrap_or(a)
            .max(Rational::ZERO);
        if cue.start >= cue.end {
            cue.start = a;
            cue.end = b;
        }
    }
}
