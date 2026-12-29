use lumit_core::anim::Property;
use lumit_core::fx::drivers::driven_param;
use lumit_core::model::{comp_context, context_reader, placement, Composition, EffectValue};
use lumit_core::time::Rational;
use serde::Deserialize;
use serde_json::{json, Value};

use super::effects::{find_effect, row_of, Which};
use super::keys::PROPERTIES;
use super::{bad, exact, find_comp, find_layer, Time};
use crate::{Host, ScriptError};

const MOST: usize = 100_000;

fn seconds(comp: &Composition, times: &[Time]) -> Result<Vec<Rational>, ScriptError> {
    if times.is_empty() || times.len() > MOST {
        return Err(bad("Give 1 to 100000 times."));
    }
    times.iter().map(|t| t.at(comp.frame_rate)).collect()
}

fn one_or_many(mut values: Vec<f64>) -> Value {
    match values.len() {
        1 => json!(values.remove(0)),
        _ => json!(values),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SampleArgs {
    comp: String,
    layer: String,
    times: Vec<Time>,
    property: Option<String>,
    effect: Option<Which>,
    param: Option<String>,
}

pub(super) fn layer_sample(host: &dyn Host, a: SampleArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let times = seconds(comp, &a.times)?;
    let values: Vec<Value> = match (a.property, a.effect, a.param) {
        (Some(name), None, None) if name == "retime" => {
            if matches!(layer.kind, lumit_core::model::LayerKind::Sequence { .. }) {
                return Err(bad("Each clip on a Sequence layer has its own Retime."));
            }
            times
                .iter()
                .map(|t| {
                    let lt = lumit_core::time::layer_time(t.to_f64(), layer.start_offset.0);
                    json!(layer.source_time_at(lt))
                })
                .collect()
        }
        (Some(name), None, None) => {
            let channels = PROPERTIES
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, c)| *c)
                .ok_or_else(|| {
                    let names: Vec<&str> = PROPERTIES.iter().map(|(n, _)| *n).collect();
                    bad(format!("property is one of {}, retime.", names.join(", ")))
                })?;
            let props: Vec<&Property> = channels.iter().filter_map(|c| layer.prop(*c)).collect();
            if props.is_empty() {
                return Err(bad(format!("{} has no {name}.", layer.name)));
            }
            times
                .iter()
                .map(|t| {
                    let t = t.to_f64();
                    let context = comp_context(&doc, comp, t);
                    let read = context_reader(&context, t);
                    one_or_many(props.iter().map(|p| read(layer, p)).collect())
                })
                .collect()
        }
        (None, Some(which), Some(param)) => {
            let e = &layer.effects[find_effect(layer, &which)?];
            let row = row_of(e, &param).ok_or_else(|| {
                ScriptError::NotFound(format!(
                    "{} has no control called {param}.",
                    e.effect.match_name
                ))
            })?;
            let channels: Vec<&Property> = match &row.value {
                EffectValue::Float(p) => vec![p],
                EffectValue::Point(x, y) => vec![x, y],
                EffectValue::Colour(c) => c.iter().collect(),
                EffectValue::Bool(on) => return Ok(still(&times, json!(on))),
                EffectValue::Choice(n) => return Ok(still(&times, json!(n))),
                EffectValue::Seed(_) => {
                    let at = |t: &Rational| {
                        lumit_core::time::layer_time(t.to_f64(), layer.start_offset.0)
                    };
                    let values = times.iter().map(|t| json!(row.seed_at(at(t)))).collect();
                    return Ok(sampled(&times, values));
                }
                _ => {
                    return Err(bad(format!(
                        "{param} is not a number, a point or a colour."
                    )))
                }
            };
            times
                .iter()
                .map(|t| {
                    let t = t.to_f64();
                    let context = comp_context(&doc, comp, t);
                    let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
                    let read = context_reader(&context, t);
                    if channels.len() == 1 {
                        if let Some(value) = driven_param(
                            &layer.graph,
                            e.id,
                            &row.id,
                            (lt, lt),
                            context.clone(),
                            None,
                        ) {
                            return json!(value);
                        }
                    }
                    let mut values: Vec<_> = channels.iter().map(|p| read(layer, p)).collect();
                    if let EffectValue::Colour(colour) = &row.value {
                        let read = |p: &Property| read(layer, p);
                        lumit_core::oklab::mix_keys(
                            colour,
                            &mut values,
                            lt,
                            doc.colour_mixing,
                            &read,
                        );
                    }
                    one_or_many(values)
                })
                .collect()
        }
        _ => return Err(bad("Name a property, or an effect and its param.")),
    };
    Ok(sampled(&times, values))
}

fn still(times: &[Rational], value: Value) -> Value {
    sampled(times, vec![value; times.len()])
}

fn sampled(times: &[Rational], values: Vec<Value>) -> Value {
    json!({
        "times": times.iter().map(|t| exact(*t)).collect::<Vec<_>>(),
        "values": values,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlaceArgs {
    comp: String,
    layer: String,
    times: Vec<Time>,
    points: Option<Vec<Vec<f64>>>,
}

pub(super) fn layer_place(host: &dyn Host, a: PlaceArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let layer = find_layer(comp, &a.layer)?;
    let times = seconds(comp, &a.times)?;
    let given = a
        .points
        .map(|points| {
            if points.len() > MOST / times.len() {
                return Err(bad("Give at most 100000 points across all times."));
            }
            points
                .iter()
                .map(|p| match p.as_slice() {
                    [x, y] => Ok((*x, *y, 0.0)),
                    [x, y, z] => Ok((*x, *y, *z)),
                    _ => Err(bad(
                        "A point is [x, y] or [x, y, z] in the layer's own pixels.",
                    )),
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let places: Vec<Value> = times
        .iter()
        .map(|time| {
            let t = time.to_f64();
            let anchor;
            let points = if let Some(points) = &given {
                points.as_slice()
            } else {
                let context = comp_context(&doc, comp, t);
                let read = context_reader(&context, t);
                anchor = [placement(layer, t, &read).anchor];
                &anchor
            };
            let placed = lumit_core::layer_points::layer_points(&doc, comp, layer, t, points);
            let triple = |p: (f64, f64, f64)| json!([p.0, p.1, p.2]);
            json!({
                "time": exact(*time),
                "comp": placed.iter().map(|(w, _)| triple(*w)).collect::<Vec<_>>(),
                "picture": placed.iter().map(|(_, s)| triple(*s)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "places": places }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PoseArgs {
    comp: String,
    times: Vec<Time>,
}

pub(super) fn camera_pose(host: &dyn Host, a: PoseArgs) -> Result<Value, ScriptError> {
    let doc = host.store().snapshot();
    let comp = find_comp(&doc, &a.comp)?;
    let times = seconds(comp, &a.times)?;
    let (w, h) = (f64::from(comp.width), f64::from(comp.height));
    let poses: Vec<Value> = times
        .iter()
        .map(|time| {
            let t = time.to_f64();
            let camera = comp.active_camera(t).map(|l| l.id);
            let pose = lumit_core::track::active_camera_pose(&doc, comp, t)
                .unwrap_or_else(|| lumit_core::camera::default_pose(w, h));
            let (p, r) = (pose.position, pose.rotation_deg);
            json!({
                "time": exact(*time),
                "layer": camera,
                "position": [p.0, p.1, p.2],
                "rotation": [r.0, r.1, r.2],
                "zoom": pose.zoom,
                "depth_of_field": pose.dof,
            })
        })
        .collect();
    Ok(json!({ "poses": poses }))
}
