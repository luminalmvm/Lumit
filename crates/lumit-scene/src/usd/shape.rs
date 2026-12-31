use std::rc::Rc;

use glam::{Mat4, Vec3};

use super::bones::{Bent, Bound, Influences};
use super::stage::Prim;
use super::{solid, Build, Given};
use crate::faces::{flow, Faces, MOST_MOVING};
use crate::files::VERTEX_BYTES;
use crate::{Mesh, MorphTarget, Primitive, SceneError};

const MORPH: usize = size_of::<MorphTarget>();

pub(super) type Worn = (Option<usize>, bool, Vec<Option<usize>>);

pub(super) struct Shape {
    mesh: usize,
    times: Vec<f32>,
    skin: Option<(Rc<Vec<String>>, Mat4)>,
    bends: Rc<Vec<String>>,
}

type Made = (Primitive, Vec<u32>);
type Painted = (Option<usize>, Vec<usize>);
type Set = (Rc<Prim>, Option<usize>);

struct Corners {
    sizes: Vec<u32>,
    rows: Vec<u32>,
    points: usize,
}

impl Build<'_, '_> {
    pub(super) fn shape(
        &mut self,
        prim: &Prim,
        at: usize,
        given: &Given,
    ) -> Result<(), SceneError> {
        let look = match &given.material {
            Some(path) => self.material(path)?,
            None => None,
        };
        let sets = self.sets(prim)?;
        let worn = sets.iter().map(|s| s.1).collect();
        let key = (prim.key(), (look, given.skeleton.is_some(), worn));
        let shape = match self.shapes.get(&key) {
            Some(kept) => kept.clone(),
            None => {
                let made = match prim.kind() {
                    "Mesh" => self.mesh(prim, look, &sets, given),
                    kind => self.solid(prim, kind, look).map(Some),
                };
                let made = match made {
                    Err(SceneError::Read { .. }) => {
                        self.r.miss(prim.name())?;
                        None
                    }
                    made => made?.map(Rc::new),
                };
                self.shapes.insert(key, made.clone());
                made
            }
        };
        let Some(shape) = shape else {
            return Ok(());
        };
        self.tree.nodes[at].mesh = Some(shape.mesh);
        flow(self.r, &mut self.clip, at, &shape.times)?;
        let Some(skeleton) = &given.skeleton else {
            return Ok(());
        };
        if let Some((joints, bind)) = &shape.skin {
            self.bound.push(Bound {
                node: at,
                skeleton: skeleton.clone(),
                joints: joints.clone(),
                bind: *bind,
            });
        }
        if !shape.bends.is_empty() {
            self.bent.push(Bent {
                node: at,
                skeleton: skeleton.clone(),
                names: shape.bends.clone(),
            });
        }
        Ok(())
    }

    fn sets(&mut self, prim: &Prim) -> Result<Vec<Set>, SceneError> {
        let mut sets = Vec::new();
        for name in prim.inside() {
            let path = format!("{}/{name}", prim.path);
            let Some(set) = self.stage.prim(self.r, &path)? else {
                continue;
            };
            if set.kind() == "GeomSubset" {
                if let Some(material) = self.binding(&set)? {
                    sets.push((set, self.material(&material)?));
                }
            }
        }
        Ok(sets)
    }

    fn keep(&mut self, prim: &Prim, primitives: Vec<Primitive>) -> Shape {
        self.scene.meshes.push(Mesh {
            name: prim.name().into(),
            primitives,
            ..Mesh::default()
        });
        Shape {
            mesh: self.scene.meshes.len() - 1,
            times: Vec::new(),
            skin: None,
            bends: Rc::default(),
        }
    }

    fn solid(
        &mut self,
        prim: &Prim,
        kind: &str,
        material: Option<usize>,
    ) -> Result<Shape, SceneError> {
        let usual = if kind == "Capsule" {
            (0.5, 1.0)
        } else {
            (1.0, 2.0)
        };
        let mut size = |name: &str, or: f64| self.number(prim, name, or).map(|n| n as f32);
        let mut made = match kind {
            "Cube" => {
                let size = size("size", 2.0)?;
                solid::flat(kind, size, size)
            }
            "Plane" => solid::flat(kind, size("width", 2.0)?, size("length", 2.0)?),
            _ => solid::round(kind, size("radius", usual.0)?, size("height", usual.1)?),
        };
        self.r.take(made.positions.len() * VERTEX_BYTES)?;
        let by = match self.word(prim, "axis")?.as_str() {
            "X" => 1,
            "Y" => 2,
            _ => 0,
        };
        for v in made.positions.iter_mut().chain(&mut made.normals) {
            *v = solid::turned(*v, by);
        }
        made.material = material;
        let colours = self.value(prim, "primvars:displayColor", self.rest())?;
        if let (None, Some(c)) = (material, colours) {
            if let Some(&[r, g, b]) = c.floats().as_chunks::<3>().0.first() {
                made.colours = vec![[r, g, b, 1.0]; made.positions.len()];
            }
        }
        Ok(self.keep(prim, vec![made]))
    }

    fn points(&mut self, prim: &Prim, name: &str, time: f64) -> Result<Vec<[f32; 3]>, SceneError> {
        let value = self.value(prim, name, time)?;
        let values = value.map(|v| v.floats()).unwrap_or_default();
        self.r.brief(values.len() * 4)?;
        let points = values.as_chunks::<3>().0.iter();
        let sound = |&p: &[f32; 3]| Some(p).filter(|&p| Vec3::from(p).is_finite());
        Ok(points.map(|p| sound(p).unwrap_or_default()).collect())
    }

    fn spread<const N: usize>(
        &mut self,
        prim: &Prim,
        name: &str,
        time: f64,
        shape: &Corners,
        faces: &Faces,
    ) -> Result<Option<Vec<[f32; N]>>, SceneError> {
        let Some(values) = self.value(prim, name, time)?.map(|v| v.floats()) else {
            return Ok(None);
        };
        let order = self.value(prim, &format!("{name}:indices"), time)?;
        let order = order.map(|v| v.whole());
        let values = values.as_chunks::<N>().0;
        let count = order.as_ref().map_or(values.len(), |o| o.len());
        let how = prim.told(name, |p| (!p.spread.is_empty()).then(|| p.spread.clone()));
        let how = how.unwrap_or_else(|| {
            let kinds = [
                (1, "constant"),
                (shape.points, "vertex"),
                (shape.rows.len(), "faceVarying"),
                (shape.sizes.len(), "uniform"),
            ];
            let found = kinds.iter().find(|k| k.0 == count);
            found.map_or("", |k| k.1).into()
        });
        self.r.brief(shape.rows.len().saturating_mul(N * 4))?;
        let pick = |k: u32| {
            let k = match &order {
                Some(order) => usize::try_from(*order.get(k as usize)?).ok()?,
                None => k as usize,
            };
            values.get(k).copied()
        };
        Ok(match how.as_str() {
            "constant" => pick(0).map(|v| vec![v; shape.rows.len()]),
            "vertex" | "varying" => faces.corners.iter().map(|&c| pick(c)).collect(),
            "faceVarying" => shape.rows.iter().map(|&c| pick(c)).collect(),
            "uniform" => {
                let sizes = shape.sizes.iter().enumerate();
                let each = sizes.flat_map(|(f, &n)| std::iter::repeat_n(f as u32, n as usize));
                each.map(pick).collect()
            }
            _ => None,
        })
    }

    fn mesh(
        &mut self,
        prim: &Prim,
        look: Option<usize>,
        sets: &[Set],
        given: &Given,
    ) -> Result<Option<Shape>, SceneError> {
        let now = self.rest();
        let points = self.points(prim, "points", now)?;
        let sizes = self.value(prim, "faceVertexCounts", now)?;
        let order = self.value(prim, "faceVertexIndices", now)?;
        let (Some(sizes), Some(order)) = (sizes, order) else {
            return Ok(None);
        };
        let (sizes, order) = (sizes.whole(), order.whole());
        self.r.take(order.len().saturating_mul(16))?;
        let flipped = self.word(prim, "orientation")? == "leftHanded";
        let mut shape = Corners {
            sizes: sizes.iter().map(|&n| n.max(0) as u32).collect(),
            rows: Vec::with_capacity(order.len()),
            points: points.len(),
        };
        let mut end = 0usize;
        for &size in &shape.sizes {
            let start = end;
            end = start.saturating_add(size as usize);
            if end > order.len() {
                return Err(self.r.fail("its faces don't add up"));
            }
            let face = start as u32..end as u32;
            if flipped {
                shape.rows.extend(face.rev());
            } else {
                shape.rows.extend(face);
            }
        }
        let corners = shape.rows.iter().map(|&row| order[row as usize] as u32);
        let mut faces = Faces::new(
            self.r,
            &points,
            shape.sizes.iter().copied(),
            corners.collect(),
        )?;

        let normals = match prim.attr("primvars:normals") {
            Some(_) => "primvars:normals",
            None => "normals",
        };
        let kind = self.word(prim, "subdivisionScheme")?;
        let smooth = kind != "none" && kind != "bilinear";
        let up = |b: &mut Self, faces: &Faces, points: &[[f32; 3]], time: f64| {
            let given = b.spread::<3>(prim, normals, time, &shape, faces)?;
            Ok::<_, SceneError>(match given {
                Some(given) => {
                    let each = given.into_iter().map(Vec3::from);
                    each.map(|n| n.normalize_or(Vec3::Y).to_array()).collect()
                }
                None => faces.shade(points, smooth),
            })
        };
        faces.normals = up(self, &faces, &points, now)?;

        let mut times = self.times(prim, ["points"], false)?;
        let topology = ["faceVertexCounts", "faceVertexIndices"];
        if !self.times(prim, topology, false)?.is_empty() {
            times.clear();
        }
        times.truncate(usize::from(u16::MAX));
        if prim
            .attr(normals)
            .is_some_and(|a| a.times().next().is_some())
        {
            for &time in times.iter().skip(1) {
                let turned = up(self, &faces, &points, time)?;
                faces.seam(&turned);
            }
        }

        let mut made: Vec<Made> = Vec::new();
        let colours = self.spread::<3>(prim, "primvars:displayColor", now, &shape, &faces)?;
        let colours = colours.unwrap_or_default();
        let colours: Vec<[f32; 4]> = colours.iter().map(|&[r, g, b]| [r, g, b, 1.0]).collect();
        let usual = self.usual_uv(prim);
        let mut worn = None;
        for (material, list) in self.painted(prim, shape.sizes.len(), look, sets)? {
            let look = material.and_then(|m| self.looks.get(m));
            let (sets, painted) = look.map_or((&[][..], true), |l| (&l.sets[..], l.painted));
            let wanted = (sets.to_vec(), painted);
            if worn.as_ref() != Some(&wanted) {
                let mut lists = [const { Vec::new() }; 2];
                for (k, uv) in lists.iter_mut().enumerate() {
                    let named = wanted.0.get(k).map(|n| format!("primvars:{n}"));
                    let named = named.filter(|n| prim.attr(n).is_some());
                    let Some(name) = named.or(usual.clone().filter(|_| k == 0)) else {
                        continue;
                    };
                    let found = self.spread::<2>(prim, &name, now, &shape, &faces)?;
                    *uv = found.unwrap_or_default();
                    uv.iter_mut().for_each(|uv| uv[1] = 1.0 - uv[1]);
                }
                [faces.uv0, faces.uv1] = lists;
                faces.colours = if painted { colours.clone() } else { Vec::new() };
                worn = Some(wanted);
            }
            made.push(faces.primitive(self.r, list, material)?);
        }
        made.retain(|m| !m.0.indices.is_empty());
        if made.is_empty() {
            return Ok(None);
        }

        let weights = match &given.skeleton {
            Some(_) => self.influences(prim, shape.points)?,
            None => None,
        };
        let mut skin = None;
        if let Some(Influences { joints, bind, each }) = weights {
            for (p, from) in &mut made {
                let mine = from.iter().map(|&c| {
                    let v = faces.corners[c as usize] as usize;
                    each[if each.len() == 1 { 0 } else { v }]
                });
                (p.joints, p.weights) = mine.unzip();
            }
            skin = Some((joints, bind));
        }
        let more = made.iter().map(|m| m.1.len()).sum::<usize>();
        let more = more.saturating_mul(24 * times.len().saturating_sub(1));
        self.moving = self.moving.saturating_add(more);
        if self.moving > MOST_MOVING {
            self.moving -= more;
            times.clear();
        }
        for time in times.clone().into_iter().skip(1) {
            let now = self.points(prim, "points", time)?;
            if now.len() != shape.points {
                made.iter_mut().for_each(|m| m.0.morph_targets.clear());
                times.clear();
                break;
            }
            let turned = up(self, &faces, &now, time)?;
            for (p, from) in &mut made {
                self.r.take(MORPH + from.len() * 24)?;
                p.morph_targets.push(faces.shift(from, &now, &turned));
            }
        }
        let bends = match times.is_empty() && given.skeleton.is_some() {
            true => self.bends(prim, &faces, &mut made)?,
            false => Rc::default(),
        };
        let kept = self.keep(prim, made.into_iter().map(|m| m.0).collect());
        Ok(Some(Shape {
            times: self.seconds(&times),
            skin,
            bends,
            ..kept
        }))
    }

    fn usual_uv(&self, prim: &Prim) -> Option<String> {
        let texture = |name: &&str| {
            let kind = prim.told(name, |p| Some(p.kind.clone()));
            name.starts_with("primvars:") && kind.is_some_and(|k| k.starts_with("texCoord2"))
        };
        let mut names: Vec<&str> = prim.names().filter(texture).collect();
        names.sort_by_key(|n| (*n != "primvars:st", *n));
        let st = || prim.attr("primvars:st").map(|_| "primvars:st");
        names.first().copied().or_else(st).map(Into::into)
    }

    fn painted(
        &mut self,
        prim: &Prim,
        count: usize,
        look: Option<usize>,
        sets: &[Set],
    ) -> Result<Vec<Painted>, SceneError> {
        self.r.take(count.saturating_mul(16))?;
        let mut owner = vec![Some(0); count];
        let mut lists = vec![(look, Vec::new())];
        for (set, material) in sets {
            let faces = self.value(set, "indices", self.rest())?;
            let faces = faces.map(|v| v.whole()).unwrap_or_default();
            self.r.step(0, faces.len())?;
            for &face in faces.iter() {
                if let Some(owner) = usize::try_from(face).ok().and_then(|f| owner.get_mut(f)) {
                    *owner = Some(lists.len());
                }
            }
            lists.push((*material, Vec::new()));
        }
        let holes = self.value(prim, "holeIndices", self.rest())?;
        for &face in holes.map(|v| v.whole()).unwrap_or_default().iter() {
            if let Some(owner) = usize::try_from(face).ok().and_then(|f| owner.get_mut(f)) {
                *owner = None;
            }
        }
        for (face, owner) in owner.into_iter().enumerate() {
            if let Some(owner) = owner {
                lists[owner].1.push(face);
            }
        }
        lists.retain(|l| !l.1.is_empty());
        Ok(lists)
    }

    fn bends(
        &mut self,
        prim: &Prim,
        faces: &Faces,
        made: &mut [Made],
    ) -> Result<Rc<Vec<String>>, SceneError> {
        let names = self.words(prim, "skel:blendShapes")?;
        let targets = prim.targets(self.r, "skel:blendShapeTargets")?;
        if names.len() != targets.len() {
            return Ok(Rc::default());
        }
        for path in &targets {
            let mut moved: Vec<[Vec3; 2]> = Vec::new();
            if let Some(target) = self.stage.prim(self.r, path)? {
                let by = self.points(&target, "offsets", self.rest())?;
                let turned = self.points(&target, "normalOffsets", self.rest())?;
                let which = self.value(&target, "pointIndices", self.rest())?;
                let which = which.map(|v| v.whole());
                let count = faces.corners.iter().max().map_or(0, |&c| c as usize + 1);
                self.r.take(count.saturating_mul(24))?;
                moved = vec![[Vec3::ZERO; 2]; count];
                for (k, &by) in by.iter().enumerate() {
                    let v = match &which {
                        Some(which) => which.get(k).and_then(|&v| usize::try_from(v).ok()),
                        None => Some(k),
                    };
                    if let Some(slot) = v.and_then(|v| moved.get_mut(v)) {
                        let turned = turned.get(k).copied().unwrap_or_default();
                        *slot = [by.into(), turned.into()];
                    }
                }
            }
            for (p, from) in made.iter_mut() {
                self.r.take(MORPH + from.len() * 24)?;
                let mut target = MorphTarget::default();
                for &c in from.iter() {
                    let moved = moved.get(faces.corners[c as usize] as usize);
                    let [by, turned] = moved.copied().unwrap_or_default();
                    target.positions.push(by.to_array());
                    target.normals.push(turned.to_array());
                }
                p.morph_targets.push(target);
            }
        }
        Ok(names)
    }
}
