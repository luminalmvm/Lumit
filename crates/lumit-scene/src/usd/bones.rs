use std::collections::HashMap;
use std::rc::Rc;

use glam::{DMat4, Mat4, Quat, Vec3};

use super::layer::Value;
use super::stage::Prim;
use super::Build;
use crate::faces::{heaviest, node, turns};
use crate::{Channel, Interpolation, Path, SceneError, Skin};

const PARTS: [&str; 3] = ["translations", "rotations", "scales"];

pub(super) struct Bones {
    nodes: HashMap<String, usize>,
    order: Vec<String>,
    binds: HashMap<String, Mat4>,
    animation: Option<Rc<Prim>>,
}

pub(super) struct Bound {
    pub node: usize,
    pub skeleton: Rc<str>,
    pub joints: Rc<Vec<String>>,
    pub bind: Mat4,
}

pub(super) struct Bent {
    pub node: usize,
    pub skeleton: Rc<str>,
    pub names: Rc<Vec<String>>,
}

pub(super) struct Influences {
    pub joints: Rc<Vec<String>>,
    pub bind: Mat4,
    pub each: Vec<([u16; 4], [f32; 4])>,
}

impl Build<'_, '_> {
    fn matrices(&mut self, prim: &Prim, name: &str) -> Result<Vec<Mat4>, SceneError> {
        let values = self.numbers(prim, name, self.rest())?;
        self.r.take(values.len() * 8)?;
        let each = values.as_chunks::<16>().0.iter();
        Ok(each.map(|m| DMat4::from_cols_array(m).as_mat4()).collect())
    }

    pub(super) fn influences(
        &mut self,
        prim: &Prim,
        points: usize,
    ) -> Result<Option<Influences>, SceneError> {
        const WHICH: &str = "primvars:skel:jointIndices";
        const MUCH: &str = "primvars:skel:jointWeights";
        let which = self.value(prim, WHICH, self.rest())?;
        let much = self.value(prim, MUCH, self.rest())?;
        let (Some(which), Some(much)) = (which, much) else {
            return Ok(None);
        };
        let (which, much) = (which.whole(), much.floats());
        let one = prim
            .told(WHICH, |p| (p.spread == "constant").then_some(()))
            .is_some();
        let count = if one { 1 } else { points };
        let wide = which.len() / count.max(1);
        if wide == 0 || which.len() != much.len() || which.len() != wide * count {
            return Ok(None);
        }
        self.r.take(count.saturating_mul(24))?;
        self.r.step(0, which.len())?;
        let mut mine = Vec::new();
        let each = which
            .chunks(wide)
            .zip(much.chunks(wide))
            .map(|(which, much)| {
                mine.clear();
                let pairs = much.iter().zip(which).filter(|p| *p.0 > 0.0);
                mine.extend(pairs.map(|(&w, &j)| (w, u16::try_from(j).unwrap_or(u16::MAX))));
                heaviest(&mut mine)
            });
        let each = each.collect();
        let bind = self.matrices(prim, "primvars:skel:geomBindTransform")?;
        Ok(Some(Influences {
            joints: self.words(prim, "skel:joints")?,
            bind: bind.first().copied().unwrap_or(Mat4::IDENTITY),
            each,
        }))
    }

    pub(super) fn bones(
        &mut self,
        prim: &Prim,
        at: usize,
        animation: Option<&str>,
    ) -> Result<(), SceneError> {
        let order = self.words(prim, "joints")?;
        let binds = self.matrices(prim, "bindTransforms")?;
        let rests = self.matrices(prim, "restTransforms")?;
        let animation = match animation {
            Some(path) => self.stage.prim(self.r, path)?,
            None => None,
        };
        let mut driven: HashMap<String, usize> = HashMap::new();
        let mut times = Vec::new();
        let mut poses = Vec::new();
        if let Some(animation) = &animation {
            let names = self.words(animation, "joints")?;
            driven.extend(names.iter().enumerate().map(|(k, n)| (n.clone(), k)));
            times = self.times(animation, PARTS, false)?;
            for &time in [self.rest()].iter().chain(&times) {
                poses.push(self.posed(animation, names.len(), time)?);
            }
        }
        let seconds = self.seconds(&times);
        let mut made = Bones {
            nodes: HashMap::new(),
            order: order.to_vec(),
            binds: HashMap::new(),
            animation,
        };
        for (k, name) in order.iter().enumerate() {
            let above = name.match_indices('/').rev();
            let above = above.map(|(at, _)| &name[..at]);
            let above = above.clone().find(|a| made.nodes.contains_key(*a));
            let bind = binds.get(k).copied().unwrap_or(Mat4::IDENTITY);
            let pose = driven.get(name).filter(|&&k| {
                let first = poses.first();
                first.is_some_and(|p: &Vec<Mat4>| k < p.len())
            });
            let rest = match (pose, rests.get(k)) {
                (Some(&pose), _) => poses[0][pose],
                (None, Some(&rest)) => rest,
                _ => {
                    let above = above.and_then(|a| made.binds.get(a));
                    above.copied().unwrap_or(Mat4::IDENTITY).inverse() * bind
                }
            };
            let parent = above.map_or(at, |a| made.nodes[a]);
            let last = name.rsplit('/').next().unwrap_or_default();
            let joint = self
                .tree
                .add(self.r, Some(parent), node(last.into(), rest))?;
            if let Some(&pose) = pose {
                self.r.take(times.len().saturating_mul(120))?;
                let places = poses[1..]
                    .iter()
                    .map(|p| p.get(pose).copied().unwrap_or(rest));
                let places: Vec<Mat4> = places.collect();
                if !places.is_empty() {
                    let how = Interpolation::Linear;
                    turns(&mut self.clip, joint, how, &seconds, &places);
                }
            }
            made.nodes.insert(name.clone(), joint);
            made.binds.insert(name.clone(), bind);
        }
        self.skeletons.insert(prim.path.clone(), made);
        Ok(())
    }

    fn posed(&mut self, prim: &Prim, count: usize, time: f64) -> Result<Vec<Mat4>, SceneError> {
        let [at, turn, size] = PARTS;
        let mut read = |name: &str| self.value(prim, name, time);
        let read = [read(at)?, read(turn)?, read(size)?];
        let [at, turn, size] = read.map(|v| v.map(|v: Value| v.floats()).unwrap_or_default());
        self.r.take(count.saturating_mul(64))?;
        let pose = (0..count).map_while(|k| {
            let &[x, y, z] = at.as_chunks::<3>().0.get(k)?;
            let &[w, i, j, l] = turn.as_chunks::<4>().0.get(k)?;
            let size = size.as_chunks::<3>().0.get(k).copied().unwrap_or([1.0; 3]);
            let turn = Quat::from_xyzw(i, j, l, w);
            let turn = match turn.length_squared() > 0.0 {
                true => turn.normalize(),
                false => Quat::IDENTITY,
            };
            let place = Vec3::new(x, y, z);
            Some(Mat4::from_scale_rotation_translation(
                size.into(),
                turn,
                place,
            ))
        });
        Ok(pose.collect())
    }

    pub(super) fn join_bones(&mut self) -> Result<(), SceneError> {
        for bound in std::mem::take(&mut self.bound) {
            let Some(bones) = self.skeletons.get(&*bound.skeleton) else {
                continue;
            };
            let names = match bound.joints.is_empty() {
                true => &bones.order,
                false => &*bound.joints,
            };
            self.r.take(names.len().saturating_mul(80))?;
            let bind = |name: &String| {
                let bind = bones.binds.get(name).copied().unwrap_or(Mat4::IDENTITY);
                (bind.inverse() * bound.bind).to_cols_array_2d()
            };
            let joint = |name: &String| bones.nodes.get(name).copied().unwrap_or(usize::MAX);
            self.scene.skins.push(Skin {
                joints: names.iter().map(joint).collect(),
                inverse_bind: names.iter().map(bind).collect(),
                ..Skin::default()
            });
            self.tree.nodes[bound.node].skin = Some(self.scene.skins.len() - 1);
        }
        for bent in std::mem::take(&mut self.bent) {
            let bones = self.skeletons.get(&*bent.skeleton);
            let Some(animation) = bones.and_then(|b| b.animation.clone()) else {
                continue;
            };
            const MUCH: &str = "blendShapeWeights";
            let names = self.words(&animation, "blendShapes")?;
            self.r.step(0, names.len())?;
            let places = names.iter().enumerate().rev();
            let places: HashMap<&String, usize> = places.map(|(k, name)| (name, k)).collect();
            let from = bent.names.iter().map(|name| places.get(name).copied());
            let from: Vec<Option<usize>> = from.collect();
            let much = |b: &mut Self, time: f64| {
                b.r.take(from.len().saturating_mul(4))?;
                let all = b.numbers(&animation, MUCH, time)?;
                let much =
                    |k: &Option<usize>| k.and_then(|k| all.get(k)).map_or(0.0, |&v| v as f32);
                let each = from.iter().map(much);
                Ok::<Vec<f32>, SceneError>(each.collect())
            };
            let rest = much(self, self.rest())?;
            self.tree.nodes[bent.node].weights = rest;
            let times = self.times(&animation, [MUCH], false)?;
            let mut values = Vec::new();
            for &time in &times {
                values.extend(much(self, time)?);
            }
            if !times.is_empty() {
                self.clip.channels.push(Channel {
                    node: bent.node,
                    path: Path::Weights,
                    interpolation: Interpolation::Linear,
                    times: self.seconds(&times),
                    values,
                });
            }
        }
        Ok(())
    }
}
