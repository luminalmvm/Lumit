use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use glam::{DMat4, DQuat, DVec3, Mat4};

use crate::curves::between;
use crate::faces::{node, turns, Tree, MOST_MOVING};
use crate::files::Reader;
use crate::{Camera, Channel, Clip, Interpolation, ModelScene, Path, Projection, SceneError};

use bones::{Bent, Bones, Bound};
use layer::{Clock, Value};
use look::Look;
use shape::{Shape, Worn};
use stage::{told, Prim, Stage};

mod binary;
mod bones;
mod layer;
mod look;
mod package;
mod shape;
mod solid;
mod stage;
mod text;

const RATE: f64 = 24.0;
const LATEST: f64 = 1e9;
const UNSEEN: [&str; 8] = [
    "Material",
    "Shader",
    "NodeGraph",
    "GeomSubset",
    "SkelAnimation",
    "BlendShape",
    "RenderSettings",
    "Backdrop",
];
const SHAPES: [&str; 7] = [
    "Mesh", "Cube", "Sphere", "Cylinder", "Cone", "Capsule", "Plane",
];

const INSTANCED: [&str; 6] = [
    "protoIndices",
    "positions",
    "orientations",
    "scales",
    "ids",
    "invisibleIds",
];

type Key = Vec<(usize, usize, Clock)>;

#[derive(Clone, Default)]
struct Given {
    material: Option<Rc<str>>,
    skeleton: Option<Rc<str>>,
    animation: Option<Rc<str>>,
}

struct Build<'r, 'f> {
    r: &'r mut Reader<'f>,
    stage: &'r mut Stage,
    base: Mat4,
    start: Option<f64>,
    end: f64,
    rate: f64,
    scene: ModelScene,
    tree: Tree,
    clip: Clip,
    moving: usize,
    shapes: HashMap<(Key, Worn), Option<Rc<Shape>>>,
    looks: Vec<Look>,
    materials: HashMap<Key, Option<usize>>,
    textures: HashMap<look::Picture, Option<usize>>,
    skeletons: HashMap<String, Bones>,
    bound: Vec<Bound>,
    bent: Vec<Bent>,
}

pub(crate) fn dependants(r: &mut Reader) -> Vec<PathBuf> {
    let Ok(mut stage) = Stage::open(r) else {
        return Vec::new();
    };
    let _ = build(r, &mut stage);
    stage.files
}

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let mut stage = Stage::open(r)?;
    let Build {
        mut scene,
        tree,
        mut clip,
        start,
        ..
    } = build(r, &mut stage)?;
    if scene.meshes.is_empty() && scene.cameras.is_empty() {
        return Err(r.fail("it has no faces"));
    }
    scene.nodes = tree.nodes;
    let times = clip
        .channels
        .iter()
        .filter_map(|c| c.times.first().copied());
    let first = match start {
        Some(_) => 0.0,
        None => times.fold(f32::INFINITY, f32::min),
    };
    clip.duration = 0.0;
    for time in clip.channels.iter_mut().flat_map(|c| &mut c.times) {
        *time -= first;
        clip.duration = clip.duration.max(*time);
    }
    if !clip.channels.is_empty() {
        scene.clips.push(clip);
    }
    Ok(scene)
}

fn build<'r, 'f>(r: &'r mut Reader<'f>, stage: &'r mut Stage) -> Result<Build<'r, 'f>, SceneError> {
    let root = stage.root();
    let up = match root.up.as_str() {
        "Z" => Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        _ => Mat4::IDENTITY,
    };
    let metres = root.metres.unwrap_or(0.01) as f32;
    let (start, end) = (root.start, root.end.unwrap_or(f64::INFINITY));
    let rate = root.rate.unwrap_or(RATE);
    let mut build = Build {
        r,
        stage,
        base: Mat4::from_scale(glam::Vec3::splat(metres)) * up,
        start,
        end: end.max(start.unwrap_or(end)),
        rate,
        scene: ModelScene::default(),
        tree: Tree::default(),
        clip: Clip::default(),
        moving: 0,
        shapes: HashMap::new(),
        looks: Vec::new(),
        materials: HashMap::new(),
        textures: HashMap::new(),
        skeletons: HashMap::new(),
        bound: Vec::new(),
        bent: Vec::new(),
    };
    build.walk()?;
    build.join_bones()?;
    Ok(build)
}

struct Visit {
    path: String,
    parent: Option<usize>,
    alone: bool,
    given: Given,
}

impl Build<'_, '_> {
    fn walk(&mut self) -> Result<(), SceneError> {
        let mut stack = Vec::new();
        if let Some(top) = self.stage.prim(self.r, "")? {
            self.descend(&top, None, &Given::default(), &mut stack)?;
        }
        while let Some(visit) = stack.pop() {
            self.r.step(1, 0)?;
            let Some(prim) = self.stage.prim(self.r, &visit.path)? else {
                continue;
            };
            let kind = prim.kind();
            if !prim.shown() || UNSEEN.contains(&kind) {
                continue;
            }
            let hidden = self.hidden(&prim)?;
            if hidden && kind != "Skeleton" {
                continue;
            }
            let mut given = visit.given;
            for (slot, name) in [
                (&mut given.skeleton, "skel:skeleton"),
                (&mut given.animation, "skel:animationSource"),
            ] {
                if let Some(own) = prim.targets(self.r, name)?.first() {
                    *slot = Some(own.as_str().into());
                }
            }
            given.material = self.binding(&prim)?.or(given.material);
            let placed = prim.attr("xformOpOrder").is_some();
            let at = match visit.parent {
                Some(parent) if visit.alone && !placed && SHAPES.contains(&kind) => parent,
                parent => self.place(&prim, parent)?,
            };
            match kind {
                "Camera" => self.camera(&prim, at)?,
                "Skeleton" => self.bones(&prim, at, given.animation.as_deref())?,
                "PointInstancer" => {
                    self.instances(&prim, at, &given, &mut stack)?;
                    continue;
                }
                _ if SHAPES.contains(&kind) => self.shape(&prim, at, &given)?,
                _ => {}
            }
            if !hidden {
                self.descend(&prim, Some(at), &given, &mut stack)?;
            }
        }
        Ok(())
    }

    fn descend(
        &mut self,
        prim: &Prim,
        parent: Option<usize>,
        given: &Given,
        stack: &mut Vec<Visit>,
    ) -> Result<(), SceneError> {
        let inside = prim.inside();
        self.r
            .take(inside.len().saturating_mul(200 + prim.path.len()))?;
        stack.extend(inside.iter().rev().map(|name| Visit {
            path: format!("{}/{name}", prim.path),
            parent,
            alone: inside.len() == 1,
            given: given.clone(),
        }));
        Ok(())
    }

    fn rest(&self) -> f64 {
        self.start.unwrap_or(f64::NEG_INFINITY)
    }

    fn value(&mut self, prim: &Prim, name: &str, time: f64) -> Result<Option<Value>, SceneError> {
        match prim.attr(name) {
            Some(attr) => {
                let turning = name.starts_with("xformOp:orient")
                    || matches!(name, "rotations" | "orientations");
                let found = attr.at(self.r, time, turning);
                found.or_else(|e| told(self.r, e, prim.name()).map(|()| None))
            }
            None => Ok(None),
        }
    }

    fn numbers(&mut self, prim: &Prim, name: &str, time: f64) -> Result<Vec<f64>, SceneError> {
        let value = self.value(prim, name, time)?;
        Ok(value.map(|v| v.numbers()).unwrap_or_default())
    }

    fn number(&mut self, prim: &Prim, name: &str, or: f64) -> Result<f64, SceneError> {
        let found = self.numbers(prim, name, self.rest())?;
        Ok(found
            .first()
            .copied()
            .filter(|n| n.is_finite())
            .unwrap_or(or))
    }

    fn words(&mut self, prim: &Prim, name: &str) -> Result<Rc<Vec<String>>, SceneError> {
        let value = self.value(prim, name, self.rest())?;
        Ok(value.map(|v| v.words()).unwrap_or_default())
    }

    fn word(&mut self, prim: &Prim, name: &str) -> Result<String, SceneError> {
        Ok(self.words(prim, name)?.first().cloned().unwrap_or_default())
    }

    fn hidden(&mut self, prim: &Prim) -> Result<bool, SceneError> {
        let moving = prim
            .attr("visibility")
            .is_some_and(|a| a.times().next().is_some());
        let unseen = !moving && self.word(prim, "visibility")? == "invisible";
        Ok(unseen || matches!(self.word(prim, "purpose")?.as_str(), "proxy" | "guide"))
    }

    fn times<'n>(
        &mut self,
        prim: &Prim,
        names: impl IntoIterator<Item = &'n str>,
        turning: bool,
    ) -> Result<Vec<f64>, SceneError> {
        let mut times = Vec::new();
        for attr in names.into_iter().filter_map(|n| prim.attr(n)) {
            let from = times.len();
            let sound = attr.times().filter(|t| t.abs() < LATEST);
            times.extend(sound.map(|t| t.clamp(self.rest(), self.end)));
            self.r.take((times.len() - from).saturating_mul(16))?;
        }
        let moves = |times: &mut Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times.dedup();
            times.len() > 1
        };
        if !moves(&mut times) {
            return Ok(Vec::new());
        }
        let (first, last) = (times[0], times[times.len() - 1]);
        if turning && (last - first) / (times.len() - 1) as f64 > self.rate / 20.0 {
            times.extend(between(first, last, self.rate));
            moves(&mut times);
        }
        Ok(times)
    }

    fn seconds(&self, times: &[f64]) -> Vec<f32> {
        let start = self.start.unwrap_or(0.0);
        let seconds = times.iter().map(|t| ((t - start) / self.rate) as f32);
        seconds.collect()
    }

    fn place(&mut self, prim: &Prim, parent: Option<usize>) -> Result<usize, SceneError> {
        let order = self.words(prim, "xformOpOrder")?;
        let reset = order.iter().rposition(|n| n == "!resetXformStack!");
        let ops = &order[reset.map_or(0, |k| k + 1)..];
        let parent = parent.filter(|_| reset.is_none());
        let base = parent.map_or(self.base, |_| Mat4::IDENTITY);
        let rest = base * self.local(prim, ops, self.rest())?;
        let made = node(prim.name().into(), rest);
        let made = self.tree.add(self.r, parent, made)?;
        let names = ops.iter().map(|n| n.trim_start_matches("!invert!"));
        let turning = names
            .clone()
            .any(|n| !n.contains(":translate") && !n.contains(":scale"));
        let times = self.times(prim, names, turning)?;
        if times.is_empty() {
            return Ok(made);
        }
        self.r.take(times.len().saturating_mul(120))?;
        let mut places = Vec::with_capacity(times.len());
        for &time in &times {
            places.push(base * self.local(prim, ops, time)?);
        }
        let seconds = self.seconds(&times);
        turns(
            &mut self.clip,
            made,
            Interpolation::Linear,
            &seconds,
            &places,
        );
        Ok(made)
    }

    fn local(&mut self, prim: &Prim, ops: &[String], time: f64) -> Result<Mat4, SceneError> {
        let mut m = DMat4::IDENTITY;
        for op in ops {
            self.r.step(0, 16)?;
            let name = op.trim_start_matches("!invert!");
            let values = self.numbers(prim, name, time)?;
            let step = stepped(name.split(':').nth(1).unwrap_or(""), &values);
            let step = step.unwrap_or(DMat4::IDENTITY);
            m *= if name == op { step } else { step.inverse() };
        }
        let m = m.as_mat4();
        Ok(if m.is_finite() { m } else { Mat4::IDENTITY })
    }

    fn camera(&mut self, prim: &Prim, at: usize) -> Result<(), SceneError> {
        const LENS: [&str; 2] = ["focalLength", "verticalAperture"];
        let view = |b: &mut Self, time: f64| {
            let focal = b.numbers(prim, LENS[0], time)?.first().copied();
            let tall = b.numbers(prim, LENS[1], time)?.first().copied();
            let (focal, tall) = (focal.unwrap_or(50.0), tall.unwrap_or(15.2908));
            let yfov = 2.0 * (tall / 2.0 / focal).atan();
            Ok::<_, SceneError>((yfov as f32, tall as f32))
        };
        let (yfov, tall) = view(self, self.rest())?;
        if !(yfov > 0.0 && tall > 0.0) {
            return Ok(());
        }
        let flat = self.word(prim, "projection")? == "orthographic";
        let metres = self.stage.root().metres.unwrap_or(0.01) as f32;
        self.scene.cameras.push(Camera {
            name: prim.name().into(),
            projection: match flat {
                true => Projection::Orthographic {
                    ymag: tall / 20.0 * metres,
                },
                false => Projection::Perspective { yfov },
            },
        });
        self.tree.nodes[at].camera = Some(self.scene.cameras.len() - 1);
        let times = self.times(prim, LENS, false)?;
        if !times.is_empty() && !flat {
            let mut values = Vec::with_capacity(times.len());
            for &time in &times {
                values.push(view(self, time)?.0);
            }
            self.clip.channels.push(Channel {
                node: at,
                path: Path::YFov,
                interpolation: Interpolation::Linear,
                times: self.seconds(&times),
                values,
            });
        }
        Ok(())
    }

    fn instances(
        &mut self,
        prim: &Prim,
        at: usize,
        given: &Given,
        stack: &mut Vec<Visit>,
    ) -> Result<(), SceneError> {
        let models = prim.targets(self.r, "prototypes")?;
        let mut times = self.times(prim, INSTANCED, false)?;
        let moving = match times.is_empty() {
            true => None,
            false => self.spots(prim, &models, &times)?,
        };
        let found = match moving {
            Some(found) => found,
            None => {
                times.clear();
                let still = self.spots(prim, &models, &[self.rest()])?;
                still.unwrap_or_default()
            }
        };
        let seconds = self.seconds(&times);
        for Spots { model, k, seen } in found {
            let (from, place) = seen[0];
            let place = if from > 0 { gone(place) } else { place };
            self.r.take(200 + model.len())?;
            let made = node(format!("{} {}", prim.name(), k + 1), place);
            let made = self.tree.add(self.r, Some(at), made)?;
            let (times, places) = shown(&seconds, &seen);
            turns(&mut self.clip, made, Interpolation::Linear, &times, &places);
            stack.push(Visit {
                path: model,
                parent: Some(made),
                alone: true,
                given: given.clone(),
            });
        }
        Ok(())
    }

    fn spots(
        &mut self,
        prim: &Prim,
        models: &[String],
        times: &[f64],
    ) -> Result<Option<Vec<Spots>>, SceneError> {
        let part = |list: &[f64], k: usize, kind: &str, wide: usize| {
            let values = list.get(k * wide..(k + 1) * wide)?;
            stepped(kind, values)
        };
        let before = self.moving;
        let mut found: Vec<Spots> = Vec::new();
        let mut known = HashMap::new();
        for (t, &time) in times.iter().enumerate() {
            let which = self.value(prim, "protoIndices", time)?;
            let which = which.map(|v| v.whole()).unwrap_or_default();
            let places = self.numbers(prim, "positions", time)?;
            let turned = self.numbers(prim, "orientations", time)?;
            let sizes = self.numbers(prim, "scales", time)?;
            let unseen = self.numbers(prim, "invisibleIds", time)?;
            let unseen: HashSet<i64> = unseen.into_iter().map(|id| id as i64).collect();
            let ids = self.numbers(prim, "ids", time)?;
            if times.len() > 1 {
                self.moving = self.moving.saturating_add(which.len().saturating_mul(120));
                if self.moving > MOST_MOVING {
                    self.moving = before;
                    return Ok(None);
                }
            }
            self.r.brief(which.len().saturating_mul(120))?;
            let mut same = HashMap::new();
            for (k, &model) in which.iter().enumerate() {
                let Some(path) = usize::try_from(model).ok().and_then(|m| models.get(m)) else {
                    continue;
                };
                let Some(mut m) = part(&places, k, "translate", 3) else {
                    break;
                };
                let id = ids.get(k).map_or(k as i64, |&id| id as i64);
                if unseen.contains(&id) {
                    continue;
                }
                m *= part(&turned, k, "orient", 4).unwrap_or(DMat4::IDENTITY);
                m *= part(&sizes, k, "scale", 3).unwrap_or(DMat4::IDENTITY);
                let nth = same.entry((id, model)).or_insert(0);
                *nth += 1;
                let n = *known.entry((id, model, *nth)).or_insert(found.len());
                if n == found.len() {
                    self.r.take(200 + path.len())?;
                    found.push(Spots {
                        model: path.clone(),
                        k,
                        seen: Vec::new(),
                    });
                }
                self.r.take(120)?;
                found[n].seen.push((t, m.as_mat4()));
            }
        }
        Ok(Some(found))
    }
}

struct Spots {
    model: String,
    k: usize,
    seen: Vec<(usize, Mat4)>,
}

fn gone(place: Mat4) -> Mat4 {
    place * Mat4::from_scale(glam::Vec3::ZERO)
}

fn shown(seconds: &[f32], seen: &[(usize, Mat4)]) -> (Vec<f32>, Vec<Mat4>) {
    let (mut times, mut places) = (Vec::new(), Vec::new());
    let mut seen = seen.iter().peekable();
    let mut last: Option<Mat4> = None;
    let mut there = false;
    for (t, &second) in seconds.iter().enumerate() {
        let now = seen.next_if(|s| s.0 == t).map(|s| s.1);
        let place = now.or(last).or_else(|| seen.peek().map(|s| s.1));
        let Some(place) = place else {
            break;
        };
        let was = last.unwrap_or(place);
        if t > 0 && now.is_some() != there {
            times.push(second.next_down());
            places.push(if there { was } else { gone(place) });
        }
        if now.is_some() || there || t == 0 {
            times.push(second);
            places.push(now.unwrap_or_else(|| gone(was)));
        }
        there = now.is_some();
        last = now.or(last);
    }
    (times, places)
}

fn stepped(kind: &str, v: &[f64]) -> Option<DMat4> {
    let three = || Some(DVec3::new(*v.first()?, *v.get(1)?, *v.get(2)?));
    for (name, mut by) in [("translate", DVec3::ZERO), ("scale", DVec3::ONE)] {
        let axis = kind.strip_prefix(name).filter(|axis| axis.len() == 1);
        if let Some(axis) = axis.and_then(|axis| "XYZ".find(axis)) {
            by[axis] = *v.first()?;
            return stepped(name, &by.to_array());
        }
    }
    Some(match kind {
        "translate" => DMat4::from_translation(three()?),
        "scale" => DMat4::from_scale(three()?),
        "transform" => DMat4::from_cols_array(v.try_into().ok()?),
        "orient" => {
            let [w, x, y, z] = v.try_into().ok()?;
            let turn = DQuat::from_xyzw(x, y, z, w);
            if turn.length_squared() <= 0.0 {
                return None;
            }
            DMat4::from_quat(turn.normalize())
        }
        _ => {
            let mut m = DMat4::IDENTITY;
            for (axis, angle) in kind.strip_prefix("rotate")?.chars().zip(v) {
                let axis = match axis {
                    'X' => DVec3::X,
                    'Y' => DVec3::Y,
                    _ => DVec3::Z,
                };
                m = DMat4::from_axis_angle(axis, angle.to_radians()) * m;
            }
            m
        }
    })
}
