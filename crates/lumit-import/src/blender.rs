use std::collections::HashMap;
use std::f64::consts::PI;

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{base_layer, fresh_camera, null_layer};
use lumit_core::model::{
    CompLighting, Composition, Layer, LayerKind, LightDef, LightFalloff, LightKind, LinearColour,
    MotionBlur, ProjectItem, TransformGroup,
};
use lumit_core::time::{Duration, FrameRate};
use uuid::Uuid;

const MOST_LAYERS: usize = 10_000;
const MOST_KEYS: usize = 1_000_000;

#[derive(Debug, thiserror::Error)]
pub enum BlenderError {
    #[error("this is not a camera export from Blender")]
    NotBlender,
    #[error("this file holds more than Lumit reads from one")]
    TooLarge,
}

#[derive(Debug, Clone)]
pub struct Imported {
    pub items: Vec<ProjectItem>,
    pub comp: Uuid,
}

type Values = Vec<(f64, Vec<f64>)>;

type Point = (i64, f64, f64, f64, f64, f64);

fn curve(points: &[Point], rate: FrameRate, sampled: &Property) -> Option<Property> {
    if points.len() < 2 {
        return None;
    }
    let mut keys = Vec::with_capacity(points.len());
    for &(frame, value, _, _, _, _) in points {
        keys.push(Keyframe {
            time: rate.time_of_frame(frame).ok()?.0,
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
    }
    for (pair, i) in points.windows(2).zip(1..) {
        let span = pair[1].0.checked_sub(pair[0].0)?;
        if span <= 0 {
            return None;
        }
        let side = |dx: f64, dy: f64| {
            let influence = dx / span as f64;
            let speed = dy * rate.fps() / dx;
            (speed.is_finite() && (lumit_core::anim::MIN_INFLUENCE..=1.0).contains(&influence))
                .then_some(SideInterp::Bezier { speed, influence })
        };
        keys[i - 1].interp_out = side(pair[0].4, pair[0].5)?;
        keys[i].interp_in = side(pair[1].2, pair[1].3)?;
    }
    let candidate = Property {
        animation: Animation::Keyframed(keys),
        extra: Default::default(),
    };
    let Animation::Keyframed(samples) = &sampled.animation else {
        return None;
    };
    samples
        .iter()
        .all(|k| (candidate.value_at(k.time.to_f64()) - k.value).abs() <= 0.001)
        .then_some(candidate)
}

pub fn import(text: &str, file_stem: &str) -> Result<Imported, BlenderError> {
    let lines = || text.lines().map(str::trim);
    if !text.contains("compFromBlender") {
        return Err(BlenderError::NotBlender);
    }
    let args: Vec<&str> = lines()
        .find_map(|line| line.split_once("addComp(")?.1.split(')').next())
        .ok_or(BlenderError::NotBlender)?
        .split(',')
        .map(str::trim)
        .collect();
    let [_, width, height, _, seconds, fps, ..] = args.as_slice() else {
        return Err(BlenderError::NotBlender);
    };
    let number = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
    let rate = number(fps)
        .and_then(FrameRate::from_decimal)
        .ok_or(BlenderError::NotBlender)?;
    let side = |s: &str| {
        number(s)
            .map(|v| v.clamp(16.0, 16384.0) as u32)
            .ok_or(BlenderError::NotBlender)
    };
    let frames = number(seconds).ok_or(BlenderError::NotBlender)? * rate.fps();
    let duration = rate
        .time_of_frame(frames.round().max(1.0) as i64)
        .map_err(|_| BlenderError::NotBlender)?;
    let name = lines()
        .find_map(|line| {
            line.strip_prefix("var compName = prompt(")?
                .split("\",\"")
                .nth(1)
        })
        .map(|name| name.strip_prefix('_').unwrap_or(name))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(file_stem)
        .to_owned();

    let mut comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name,
        width: side(width)?,
        height: side(height)?,
        frame_rate: rate,
        duration: Duration(duration.0),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };

    let mut layers: Vec<Layer> = Vec::new();
    let mut vars: HashMap<&str, usize> = HashMap::new();
    let mut keys = 0_usize;
    for line in lines() {
        if let Some(raw) = line
            .strip_prefix("var lumitCurve = ")
            .and_then(|s| s.strip_suffix(';'))
        {
            let Ok((name, axis, points)) = serde_json::from_str::<(&str, &str, Vec<Point>)>(raw)
            else {
                continue;
            };
            keys = keys.saturating_add(points.len());
            if keys > MOST_KEYS {
                return Err(BlenderError::TooLarge);
            }
            let Some(layer) = vars.get(name).and_then(|&i| layers.get_mut(i)) else {
                continue;
            };
            let LayerKind::Camera { zoom, .. } = &mut layer.kind else {
                continue;
            };
            let tr = &mut layer.transform;
            let target = match axis {
                "x" => &mut tr.position_x,
                "y" => &mut tr.position_y,
                "z" => &mut tr.position_z,
                "rx" => &mut tr.orientation[0],
                "ry" => &mut tr.orientation[1],
                "rz" => &mut tr.orientation[2],
                "zoom" => zoom,
                _ => continue,
            };
            if let Some(p) = curve(&points, rate, target) {
                *target = p;
            }
            continue;
        }
        if let Some((var, made)) = line
            .strip_prefix("var ")
            .and_then(|line| line.split_once(" = newComp.layers."))
        {
            let unprefixed = var.strip_prefix('_').unwrap_or(var);
            let layer = if made.starts_with("addNull(") {
                let mut layer = null_layer(&comp);
                layer.name = unprefixed.to_owned();
                layer.switches.three_d = true;
                layer
            } else if made.starts_with("addCamera(") {
                fresh_camera(&comp, unprefixed.to_owned(), None)
            } else if made.starts_with("addLight(") {
                light(&comp, var)
            } else {
                continue;
            };
            if layers.len() >= MOST_LAYERS {
                return Err(BlenderError::TooLarge);
            }
            vars.insert(var, layers.len());
            layers.push(layer);
            continue;
        }
        let Some((var, rest)) = line.split_once(".property(\"") else {
            continue;
        };
        let Some(layer) = vars.get(var).and_then(|&i| layers.get_mut(i)) else {
            continue;
        };
        let Some((prop, call)) = rest.split_once("\").") else {
            continue;
        };
        let (fixed, values) = if let Some(value) = call
            .strip_prefix("setValue(")
            .and_then(|v| v.strip_suffix(");"))
        {
            let first = groups(value).into_iter().next();
            (
                true,
                first.map(|g| (0.0, g)).into_iter().collect::<Values>(),
            )
        } else if let Some((times, values)) = call
            .strip_prefix("setValuesAtTimes(")
            .and_then(|v| v.strip_suffix(");"))
            .and_then(|v| v.split_once("],["))
        {
            (
                false,
                numbers(times).into_iter().zip(groups(values)).collect(),
            )
        } else {
            continue;
        };
        keys = keys.saturating_add(values.len());
        if keys > MOST_KEYS {
            return Err(BlenderError::TooLarge);
        }
        let put = |targets: &mut [&mut Property], scale: f64| {
            for (axis, target) in targets.iter_mut().enumerate() {
                if let Some(made) = channel(&values, fixed, axis, scale, rate) {
                    **target = made;
                }
            }
        };
        let tr = &mut layer.transform;
        match (prop, &mut layer.kind) {
            ("position", _) => put(
                &mut [&mut tr.position_x, &mut tr.position_y, &mut tr.position_z],
                1.0,
            ),
            ("orientation", _) => put(&mut tr.orientation.each_mut(), 1.0),
            ("scale", LayerKind::Null) => put(
                &mut [&mut tr.scale_x, &mut tr.scale_y, &mut tr.scale_z],
                1.0,
            ),
            ("zoom", LayerKind::Camera { zoom, .. }) => put(&mut [zoom], 1.0),
            ("Depth of Field", LayerKind::Camera { options, .. }) => {
                options.depth_of_field = values
                    .first()
                    .and_then(|(_, v)| v.first())
                    .is_some_and(|v| *v != 0.0);
            }
            ("Focus Distance", LayerKind::Camera { options, .. }) => {
                put(&mut [&mut options.focus_distance], 1.0);
            }
            ("Aperture", LayerKind::Camera { options, .. }) => {
                put(&mut [&mut options.aperture], 1.0);
            }
            ("Blur Level", LayerKind::Camera { options, .. }) => {
                put(&mut [&mut options.blur_level], 1.0);
            }
            ("intensity", LayerKind::Light { light }) => {
                let scale = match light.kind {
                    LightKind::Parallel => 2.0 / PI,
                    LightKind::Area => 2.0 / (PI * PI),
                    _ => 0.5 / (PI * PI),
                };
                put(&mut [&mut light.intensity], scale);
            }
            ("Color", LayerKind::Light { light }) => put(&mut light.colour.each_mut(), 1.0),
            ("Cone Angle", LayerKind::Light { light }) => put(&mut [&mut light.cone_angle], 1.0),
            ("Cone Feather", LayerKind::Light { light }) => {
                put(&mut [&mut light.cone_feather], 1.0);
            }
            ("Size", LayerKind::Light { light }) => put(&mut light.size.each_mut(), 1.0),
            _ => {}
        }
    }
    if layers
        .iter()
        .any(|layer| matches!(layer.kind, LayerKind::Light { .. }))
    {
        comp.lighting = CompLighting::AfterEffects { linear: true };
    }
    layers.reverse();
    comp.layers = layers;
    let id = comp.id;
    Ok(Imported {
        items: vec![ProjectItem::Composition(comp.into())],
        comp: id,
    })
}

fn light(comp: &Composition, var: &str) -> Layer {
    let (kind, name) = [
        ("POINT_", LightKind::Point),
        ("SUN_", LightKind::Parallel),
        ("SPOT_", LightKind::Spot),
        ("AREA_", LightKind::Area),
    ]
    .into_iter()
    .find_map(|(prefix, kind)| Some((kind, var.strip_prefix(prefix)?)))
    .unwrap_or((LightKind::Point, var.strip_prefix('_').unwrap_or(var)));
    let mut def = LightDef {
        kind,
        two_node: false,
        ..LightDef::default()
    };
    if kind != LightKind::Parallel {
        def.falloff = LightFalloff::InverseSquareClamped;
        def.radius_px = Property::fixed(100.0);
    }
    base_layer(
        name.to_owned(),
        LayerKind::Light {
            light: Box::new(def),
        },
        comp.duration.0,
        TransformGroup::default(),
    )
}

fn channel(
    values: &Values,
    fixed: bool,
    axis: usize,
    scale: f64,
    rate: FrameRate,
) -> Option<Property> {
    let value = |v: &Vec<f64>| v.get(axis).map(|v| v * scale).filter(|v| v.is_finite());
    if fixed {
        return value(&values.first()?.1).map(Property::fixed);
    }
    let mut keys: Vec<Keyframe> = Vec::new();
    for (t, v) in values {
        let Some(value) = value(v) else {
            continue;
        };
        let frame = (t * rate.fps()).round();
        if !frame.is_finite() {
            continue;
        }
        let Ok(time) = rate.time_of_frame(frame as i64) else {
            continue;
        };
        if keys.last().is_some_and(|k| k.time >= time.0) {
            continue;
        }
        keys.push(Keyframe {
            time: time.0,
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
    }
    (!keys.is_empty()).then(|| Property {
        animation: Animation::Keyframed(keys),
        extra: serde_json::Map::new(),
    })
}

fn numbers(s: &str) -> Vec<f64> {
    s.split([',', '[', ']'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect()
}

fn groups(s: &str) -> Vec<Vec<f64>> {
    if s.contains('[') {
        s.split(']')
            .map(numbers)
            .filter(|g| !g.is_empty())
            .collect()
    } else {
        numbers(s).into_iter().map(|v| vec![v]).collect()
    }
}
