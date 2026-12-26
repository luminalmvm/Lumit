use super::{sweep_of, swept, turn, Clip, EffectInstance, EffectValue, Side, Sweep};
use crate::sequence::{opacity, FadeShape};

pub struct Pair<'a> {
    pub effect: &'a EffectInstance,
    pub local: f64,
    pub frame: f64,
    pub progress: f64,
    pub size: (u32, u32),
    pub from: Vec<half::f16>,
    pub to: Vec<half::f16>,
}

pub trait Plugin: Sync + Send {
    fn progress_row(&self) -> &str;
    fn render_pair(&self, pair: Pair<'_>) -> Result<Vec<half::f16>, String>;
}

pub fn plugin(name: &str) -> Option<&'static dyn Plugin> {
    crate::fx::builtins::def(name)?.transition()
}

pub fn empty(edges: &[Option<Box<EffectInstance>>; 2]) -> bool {
    edges.iter().all(Option::is_none)
}

pub fn gain(clip: &Clip, end: bool, fraction: f64, shape: FadeShape) -> f64 {
    match clip.edges[usize::from(end)].as_deref() {
        Some(e) if !e.enabled => 1.,
        Some(e) => match sweep_of(&e.effect.match_name) {
            Sweep::Both => fraction,
            Sweep::Peak { .. } => super::share(e, fraction).unwrap_or(fraction),
            _ => 1.,
        },
        None => opacity(shape, fraction),
    }
}

pub fn append(stack: &mut Vec<EffectInstance>, clip: &Clip, lt: f64) {
    if empty(&clip.edges) {
        return;
    }
    let local = lt - clip.place_start.to_f64();
    let span = clip.place_duration.to_f64();
    for (i, stored) in clip.edges.iter().enumerate() {
        let Some(fx) = stored.as_deref().filter(|e| e.enabled) else {
            continue;
        };
        let end = i == 1;
        let (elapsed, fade) = if end {
            (span - local, &clip.fade_out)
        } else {
            (local, &clip.fade_in)
        };
        let duration = fade.seconds.to_f64().min(span);
        if elapsed < 0. || elapsed >= duration || duration <= 0. {
            continue;
        }
        let (w, h) = clip.placement.as_ref().map_or((1920., 1080.), |p| p.source);
        let away = 1. - elapsed / duration;
        let name = &fx.effect.match_name;
        let mut out = if let Some(plugin) = plugin(name) {
            let mut effect = fx.clone();
            super::put(&mut effect, plugin.progress_row(), away);
            effect
        } else {
            let both = matches!(sweep_of(name), Sweep::Both | Sweep::Peak { .. });
            let mut effect = swept(
                fx,
                if end || !both { away } else { 1. - away },
                if end { Side::Out } else { Side::In },
                w,
                h,
                local,
            );
            if !end && !both {
                turn(&mut effect);
            }
            if both {
                for p in &mut effect.params {
                    if p.id == "fade" {
                        p.value = EffectValue::Bool(false);
                    }
                }
            }
            effect
        };
        crate::preset::shift_keys(std::slice::from_mut(&mut out), clip.place_start);
        stack.push(out);
    }
}
