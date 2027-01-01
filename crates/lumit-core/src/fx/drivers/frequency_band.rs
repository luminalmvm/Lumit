pub mod track;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::anim::Animation;
use crate::fx::drivers::audio_level::{
    SOURCE_CLIP, SOURCE_LAYER, SOURCE_OPTIONS, SOURCE_THIS_COMP,
};
use crate::fx::{
    params::Value, registry::DriverCx, registry::EffectDef, registry::EffectMetadata,
    registry::Signature, schema::EffectSchema, schema::EnabledCond, schema::EnabledWhen,
    schema::Port, schema::PortType,
};
use crate::group::retime::GroupClocks;
use crate::model::EffectValue;
use lumit_fx_macros::Effect;

use track::{follow, follow_keyed, follow_still, BandRange, BandWant, Reading, Shape};

pub const MATCH_NAME: &str = "frequency_band";

const OUTPUTS: &[Port] = &[
    Port::new("level", "Level", PortType::Number),
    Port::new("total", "Total", PortType::Number),
    Port::new("gate", "Gate", PortType::Number),
    Port::new("count", "Count", PortType::Number),
    Port::new("since", "Time since last", PortType::Number),
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "frequency_band",
    label = "Frequency band",
    version = 1,
    category = Drivers,
    cost = Trivial,
    roi = Exact,
    matte = false,
    enabled_when = FREQUENCY_BAND_ENABLED_WHEN,
)]
pub struct FrequencyBand {
    #[choice(options = SOURCE_OPTIONS, default = 0)]
    pub source: u32,

    #[layer(label = "Audio", self_default = false)]
    pub audio: bool,

    #[clip]
    pub clip: (),

    #[bounded(
        label = "From",
        min = 20.0,
        max = 20_000.0,
        default = 40.0,
        log = true,
        unit = Raw
    )]
    pub from: f32,

    #[bounded(
        label = "To",
        min = 20.0,
        max = 20_000.0,
        default = 120.0,
        log = true,
        unit = Raw
    )]
    pub to: f32,

    #[bounded(min = -60.0, max = 0.0, default = -40.0, unit = Raw)]
    pub floor: f32,

    #[bounded(min = -60.0, max = 0.0, default = -10.0, unit = Raw)]
    pub ceiling: f32,

    #[bounded(min = 0.0, max = 100.0, default = 50.0, unit = Percent)]
    pub threshold: f32,

    #[slider(min = 0.0, max = 2.0, default = 0.0, hard_min = 0.0, unit = Seconds)]
    pub decay: f32,

    #[slider(min = -1.0, max = 1.0, default = 0.0, unit = Seconds)]
    pub offset: f32,
}

pub const FREQUENCY_BAND_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "audio",
        on: "source",
        cond: EnabledCond::ChoiceIsNot(SOURCE_THIS_COMP),
    },
    EnabledWhen {
        param: "clip",
        on: "source",
        cond: EnabledCond::ChoiceIs(SOURCE_CLIP),
    },
];

pub struct FrequencyBandDef;

impl EffectDef for FrequencyBandDef {
    fn schema(&self) -> &'static EffectSchema {
        &<FrequencyBand as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn signature(&self) -> Signature {
        Signature::Data {
            inputs: &[],
            outputs: OUTPUTS,
        }
    }

    fn eval_driver(&self, cx: &DriverCx<'_>, push: &mut dyn FnMut(&'static str, Value)) {
        let p = FrequencyBand::read(cx.params);
        let (now, since) = reading(cx, &p);
        let out = [
            now.level as f32,
            now.total as f32,
            f32::from(u8::from(now.open)),
            now.count as f32,
            since as f32,
        ];
        for (port, v) in OUTPUTS.iter().zip(out) {
            push(port.id, Value::Float(v));
        }
    }
}

const MOVING_ROWS: [&str; 6] = ["from", "to", "floor", "ceiling", "threshold", "decay"];

fn reading(cx: &DriverCx<'_>, p: &FrequencyBand) -> (Reading, f64) {
    let ctx = cx.context;
    let lt = cx.lt;
    let unheard = (Reading::default(), lt.max(0.0));
    let (Some(tap), Some(comp)) = (cx.audio, ctx.comp.and_then(|id| ctx.document.comp(id))) else {
        return unheard;
    };
    let layer = cx.inst.layer_ref("audio");
    let (layer, clip) = match p.source {
        SOURCE_LAYER => (layer, None),
        SOURCE_CLIP => (layer, cx.inst.clip_ref("clip")),
        _ => (None, None),
    };
    if p.source != SOURCE_THIS_COMP
        && (layer.is_none() || (p.source == SOURCE_CLIP && clip.is_none()))
    {
        return unheard;
    }

    let own = ctx
        .layer
        .and_then(|id| comp.layers.iter().find(|l| l.id == id));
    let start = own.map_or(0.0, |l| l.start_offset.0.to_f64());
    let clocks = GroupClocks::new(comp);
    let retimed = own.filter(|l| !clocks.groups(l.id).is_empty());
    let local = |t: f64| retimed.map_or(t - start, |l| clocks.local_time(l, t));
    let now = match retimed {
        None => lt + start,
        Some(_) if (local(ctx.comp_time) - lt).abs() < 1e-6 => ctx.comp_time,
        Some(_) => heard_at(&local, lt, comp.duration.0.to_f64()),
    };
    let delay = f64::from(p.offset);

    let moving = MOVING_ROWS.map(|id| {
        (cx.sample_input)(id, lt).is_none()
            && matches!(cx.inst.param(id), Some(EffectValue::Float(v))
                if !matches!(v.animation, Animation::Static(_)))
    });
    let typed = [p.from, p.to, p.floor, p.ceiling, p.threshold, p.decay].map(f64::from);
    let row = |i: usize, heard: f64| {
        if !moving[i] {
            return typed[i];
        }
        cx.inst
            .float_at_with_context(MOVING_ROWS[i], local(heard + delay), Arc::clone(ctx))
            .unwrap_or(typed[i])
    };
    let range = |t: f64| {
        let (a, b) = (row(0, t), row(1, t));
        (a.min(b), a.max(b))
    };
    let frame = 1.0 / comp.frame_rate.fps().max(1.0);
    let named = |rows: std::ops::Range<usize>| {
        let mut h = DefaultHasher::new();
        for v in [start, delay, frame] {
            v.to_bits().hash(&mut h);
        }
        for i in rows {
            let (id, value) = (MOVING_ROWS[i], typed[i]);
            match cx.inst.param(id) {
                Some(EffectValue::Float(v)) if moving[i] => {
                    if v.animation.has_expression() {
                        return None;
                    }
                    format!("{:?}", v.animation).hash(&mut h);
                }
                _ if (cx.sample_input)(id, lt).is_some() => return None,
                _ => value.to_bits().hash(&mut h),
            }
        }
        retimed.is_none().then(|| h.finish())
    };
    let want = BandWant {
        layer,
        clip,
        range: if moving[0] || moving[1] {
            BandRange::Moving {
                until: now - delay,
                at: &range,
                named: named(0..2),
            }
        } else {
            let (low, high) = range(now);
            BandRange::Fixed(low, high)
        },
    };
    let Some(track) = tap.band_track(&want) else {
        return unheard;
    };
    let shape = |t: f64| Shape {
        floor: row(2, t),
        ceiling: row(3, t),
        threshold: row(4, t) / 100.0,
        decay: row(5, t),
    };
    let found = if moving[2..].contains(&true) {
        let mut held = (f64::NAN, shape(now));
        let mut on_frame = |t: f64| {
            let at = ((t + delay) / frame + 1e-6).floor();
            if at != held.0 {
                held = (at, shape(at * frame - delay));
            }
            held.1
        };
        match named(2..6) {
            Some(name) => follow_keyed(&track, now - delay, name, &mut on_frame),
            None => follow(&track, now - delay, &mut on_frame),
        }
    } else {
        follow_still(&track, now - delay, shape(now))
    };
    let since = found
        .opened
        .map_or(lt.max(0.0), |t| (lt - local(t + delay)).max(0.0));
    (found, since)
}

fn heard_at(local: &dyn Fn(f64) -> f64, lt: f64, end: f64) -> f64 {
    let (mut low, mut high) = (0.0, end.max(0.0));
    for _ in 0..48 {
        let mid = 0.5 * (low + high);
        if local(mid) < lt {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}
