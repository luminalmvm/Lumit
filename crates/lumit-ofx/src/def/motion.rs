use super::*;
use lumit_core::fx::params::Unit;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Motion {
    frame: f64,
    local: f64,
    fps: f64,
    rows: BTreeMap<String, Vec<Channel>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Channel {
    index: usize,
    #[serde(default)]
    spatial: bool,
    source: Source,
}

#[derive(Debug, Serialize, Deserialize)]
enum Source {
    Curve(Property),
    Values(Vec<f64>),
}

const REACH: i32 = 16;
const STEP: f64 = 0.125;

impl Motion {
    pub(crate) fn change(
        &self,
        (name, index): (&str, usize),
        time: f64,
        px_scale: f64,
        whole: bool,
    ) -> Option<f64> {
        if !time.is_finite() || time == self.frame {
            return None;
        }
        let channel = self.rows.get(name)?.iter().find(|row| row.index == index)?;
        let scale = if channel.spatial { px_scale } else { 1.0 };
        let at = |offset: f64| {
            let value = scale
                * match &channel.source {
                    Source::Curve(p) => p.value_at(self.local + offset / self.fps),
                    Source::Values(samples) => {
                        let x = offset / STEP + f64::from(REACH);
                        if !(0.0..=f64::from(REACH * 2)).contains(&x) {
                            return None;
                        }
                        let at = x.floor() as usize;
                        let start = *samples.get(at)?;
                        let end = samples.get(at + 1).copied().unwrap_or(start);
                        start + (end - start) * x.fract()
                    }
                };
            Some(if whole { value.round() } else { value })
        };
        let change = at(time - self.frame)? - at(0.0)?;
        change.is_finite().then_some(change)
    }
}

impl OfxEffectDef {
    pub(super) fn motion(&self, cx: &ResolveCx<'_>) -> Option<Arc<[u8]>> {
        let rate = cx.context.document.comp(cx.context.comp?)?.drawn_rate();
        let fps = rate.fps();
        let mut rows: BTreeMap<String, Vec<Channel>> = BTreeMap::new();
        for row in &cx.inst.params {
            if !moves(&row.value) {
                continue;
            }
            let Some(route) = self.routes.iter().find(|r| r.row == row.id) else {
                continue;
            };
            let spatial = self
                .schema
                .params
                .iter()
                .any(|p| p.id == route.row && p.unit == Unit::Px);
            let mut add = |index, p: &Property| {
                if matches!(p.animation, Animation::Static(_)) {
                    return;
                }
                let source = if p.animation.has_expression() {
                    Source::Values(
                        (-REACH..=REACH)
                            .map(|k| p.value_in(cx.lt + f64::from(k) * STEP / fps, &cx.context))
                            .collect(),
                    )
                } else {
                    Source::Curve(p.clone())
                };
                rows.entry(route.name.clone()).or_default().push(Channel {
                    index,
                    source,
                    spatial,
                });
            };
            match &row.value {
                EffectValue::Float(p) => add(route.component, p),
                EffectValue::Colour(c) => {
                    for (index, p) in c.iter().enumerate() {
                        add(index, p);
                    }
                }
                EffectValue::Point(x, y) => {
                    add(0, x);
                    add(1, y);
                }
                _ => {}
            }
        }
        if rows.is_empty() {
            return None;
        }
        let data = Motion {
            frame: (cx.lt * fps).round(),
            local: cx.lt,
            fps,
            rows,
        };
        serde_json::to_vec(&data).ok().map(Arc::from)
    }
}
