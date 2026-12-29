use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};

use crate::faces::{linear, node, turns, Faces, Tree, CORNER_BYTES};
use crate::files::Reader;
use crate::{
    Camera, Channel, Clip, Interpolation, Material, Mesh, ModelScene, MorphTarget, Path,
    Projection, SceneError,
};

const DATA: u64 = 1 << 63;
const KEY: usize = 16;
const COMPOUND: u32 = 0;
const SCALAR: u32 = 1;
const FLOAT: u32 = 10;
const DOUBLE: u32 = 11;
const NO_CYCLE: f64 = 1e300;
const MOST_MOVING: usize = if usize::BITS > 32 { 2 << 30 } else { 1 << 29 };

#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn whole(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn float(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn sized(&mut self, size: u32) -> Option<u32> {
        match size {
            0 => self.take(1).map(|b| u32::from(b[0])),
            1 => self
                .take(2)
                .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))),
            _ => self.whole(),
        }
    }

    fn text(&mut self, n: u32) -> Option<&'a str> {
        let text = std::str::from_utf8(self.take(n as usize)?);
        Some(text.unwrap_or_default())
    }
}

#[derive(Clone, Copy)]
struct Object<'a> {
    name: &'a str,
    meta: &'a str,
    at: u64,
}

impl Object<'_> {
    fn is(&self, schema: &str) -> bool {
        self.meta.contains("AbcGeom_") && self.meta.contains(schema)
    }

    fn is_shape(&self) -> bool {
        ["PolyMesh", "SubD", "Camera"].iter().any(|s| self.is(s))
    }
}

#[derive(Clone, Copy)]
struct Property<'a> {
    name: &'a str,
    meta: &'a str,
    kind: u32,
    pod: u32,
    extent: u32,
    first: u32,
    last: u32,
    time: u32,
    at: u64,
}

impl Property<'_> {
    fn slot(&self, k: u32) -> u64 {
        let slot = if (self.first == 0 && self.last == 0) || k < self.first {
            0
        } else {
            k.min(self.last) - self.first + 1
        };
        u64::from(slot) * if self.kind == SCALAR { 1 } else { 2 }
    }
}

struct Rows<'a> {
    data: &'a [u8],
    wide: bool,
}

impl Rows<'_> {
    fn at<const N: usize>(&self, k: usize) -> Option<[f32; N]> {
        let size = if self.wide { 8 } else { 4 };
        let from = k.checked_mul(N * size)?;
        let mut row = Bytes(self.data.get(from..from.checked_add(N * size)?)?);
        let mut out = [0.0; N];
        for slot in &mut out {
            let value = if self.wide {
                row.float()? as f32
            } else {
                f32::from_bits(row.whole()?)
            };
            if value.is_finite() {
                *slot = value;
            }
        }
        Some(out)
    }

    fn count(&self, width: usize) -> usize {
        self.data.len() / (width * if self.wide { 8 } else { 4 })
    }
}

fn index(data: &[u8], k: usize) -> Option<u32> {
    let from = k.checked_mul(4)?;
    Bytes(data.get(from..)?).whole()
}

struct Given<'a> {
    values: Property<'a>,
    index: Option<Property<'a>>,
    meta: &'a str,
}

struct Shape {
    mesh: usize,
    times: Vec<f32>,
}

struct Archive<'a> {
    bytes: &'a [u8],
    metas: Vec<&'a str>,
    clocks: Vec<(f64, Vec<f64>)>,
    top: u64,
}

impl<'a> Archive<'a> {
    fn open(r: &mut Reader, bytes: &'a [u8]) -> Result<Self, SceneError> {
        if bytes.starts_with(b"\x89HDF") {
            return Err(r.fail("it is the older HDF5 kind of Alembic"));
        }
        if !bytes.starts_with(b"Ogawa\xff") {
            return Err(r.fail("it isn't a finished Alembic file"));
        }
        let mut file = Self {
            bytes,
            metas: vec![""],
            clocks: Vec::new(),
            top: 0,
        };
        file.start(r)?.ok_or_else(|| damaged(r))?;
        Ok(file)
    }

    fn start(&mut self, r: &mut Reader) -> Result<Option<()>, SceneError> {
        let root = self.word(8);
        let part = |k: u64| self.child(root?, k);
        let (Some(top), Some(clocks), Some(metas)) = (
            part(2),
            part(4).and_then(|at| self.data(at)),
            part(5).and_then(|at| self.data(at)),
        ) else {
            return Ok(None);
        };
        self.top = top;
        r.take(clocks.len().saturating_mul(4))?;
        let mut clocks = Bytes(clocks);
        while !clocks.0.is_empty() {
            let mut one = || {
                clocks.whole()?;
                let cycle = clocks.float()?;
                let count = clocks.whole()? as usize;
                let mut times = Bytes(clocks.take(count.checked_mul(8)?)?);
                let times: Vec<f64> = std::iter::from_fn(|| times.float()).collect();
                Some((cycle, times)).filter(|c| !c.1.is_empty())
            };
            let Some(clock) = one() else {
                return Ok(None);
            };
            self.clocks.push(clock);
        }
        r.take(metas.len().saturating_mul(KEY))?;
        let mut metas = Bytes(metas);
        while !metas.0.is_empty() {
            let Some(meta) = metas.sized(0).and_then(|n| metas.text(n)) else {
                return Ok(None);
            };
            self.metas.push(meta);
        }
        Ok(Some(()))
    }

    fn word(&self, at: u64) -> Option<u64> {
        let at = usize::try_from(at).ok()?;
        let word = self.bytes.get(at..at.checked_add(8)?)?;
        Some(u64::from_le_bytes(word.try_into().ok()?))
    }

    fn count(&self, group: u64) -> u64 {
        if group == 0 || group & DATA != 0 {
            return 0;
        }
        let room = self.bytes.len() as u64 / 8;
        self.word(group).filter(|&n| n <= room).unwrap_or(0)
    }

    fn child(&self, group: u64, k: u64) -> Option<u64> {
        if k >= self.count(group) {
            return None;
        }
        self.word(group.checked_add(8)?.checked_add(k.checked_mul(8)?)?)
    }

    fn data(&self, at: u64) -> Option<&'a [u8]> {
        let from = at & !DATA;
        if at & DATA == 0 {
            return None;
        }
        if from == 0 {
            return Some(&[]);
        }
        let size = usize::try_from(self.word(from)?).ok()?;
        let from = usize::try_from(from).ok()?.checked_add(8)?;
        self.bytes.get(from..from.checked_add(size)?)
    }

    fn headers(&self, group: u64) -> &'a [u8] {
        let last = self.count(group).checked_sub(1);
        let last = last.and_then(|k| self.child(group, k));
        last.and_then(|at| self.data(at)).unwrap_or_default()
    }

    fn objects(&self, r: &mut Reader, group: u64) -> Result<Vec<Object<'a>>, SceneError> {
        let headers = self.headers(group);
        r.take(headers.len().saturating_mul(8))?;
        let mut left = Bytes(&headers[..headers.len().saturating_sub(32)]);
        let mut found = Vec::new();
        while !left.0.is_empty() {
            r.step(1, 1)?;
            let mut one = || {
                let name = left.whole()?;
                let name = left.text(name)?;
                let meta = match left.sized(0)? {
                    0xff => {
                        let size = left.whole()?;
                        left.text(size)?
                    }
                    k => self.metas.get(k as usize)?,
                };
                let at = self.child(group, found.len() as u64 + 1)?;
                Some(Object { name, meta, at })
            };
            let next = one().ok_or_else(|| damaged(r))?;
            found.push(next);
        }
        Ok(found)
    }

    fn properties(&self, r: &mut Reader, group: u64) -> Result<Vec<Property<'a>>, SceneError> {
        let headers = self.headers(group);
        r.take(headers.len().saturating_mul(KEY))?;
        let mut left = Bytes(headers);
        let mut found = Vec::new();
        while !left.0.is_empty() {
            r.step(0, 1)?;
            let mut one = || {
                let info = left.whole()?;
                let (kind, size) = (info & 3, info >> 2 & 3);
                let (mut first, mut last, mut time) = (0, 0, 0);
                if kind != COMPOUND {
                    let samples = left.sized(size)?;
                    if info & 0x200 != 0 {
                        first = left.sized(size)?;
                        last = left.sized(size)?;
                    } else if info & 0x800 == 0 {
                        first = 1;
                        last = samples.saturating_sub(1);
                    }
                    if info & 0x100 != 0 {
                        time = left.sized(size)?;
                    }
                    if last < first || last >= samples.max(1) {
                        (first, last) = (0, 0);
                    }
                }
                let name = left.sized(size)?;
                let name = left.text(name)?;
                let meta = match info >> 20 & 0xff {
                    0xff => {
                        let size = left.sized(size)?;
                        left.text(size)?
                    }
                    k => self.metas.get(k as usize)?,
                };
                Some(Property {
                    name,
                    meta,
                    kind,
                    pod: info >> 4 & 0xf,
                    extent: info >> 12 & 0xff,
                    first,
                    last,
                    time,
                    at: self.child(group, found.len() as u64)?,
                })
            };
            let next = one().ok_or_else(|| damaged(r))?;
            found.push(next);
        }
        Ok(found)
    }

    fn within(
        &self,
        r: &mut Reader,
        of: &[Property<'a>],
        name: &str,
    ) -> Result<Vec<Property<'a>>, SceneError> {
        match find(of, name).filter(|p| p.kind == COMPOUND) {
            Some(p) => self.properties(r, p.at),
            None => Ok(Vec::new()),
        }
    }

    fn sample(&self, p: &Property, k: u32) -> &'a [u8] {
        let data = self.child(p.at, p.slot(k)).and_then(|at| self.data(at));
        data.and_then(|d| d.get(KEY..)).unwrap_or_default()
    }

    fn rows(&self, p: &Property, k: u32) -> Rows<'a> {
        let wide = p.pod == DOUBLE;
        let known = wide || p.pod == FLOAT;
        Rows {
            data: if known { self.sample(p, k) } else { &[] },
            wide,
        }
    }

    fn times(&self, r: &mut Reader, p: &Property) -> Result<Option<Vec<f32>>, SceneError> {
        let stored = p.slot(p.last) < self.count(p.at);
        let Some(clock) = self.clocks.get(p.time as usize) else {
            return Ok(None);
        };
        if p.last == 0 || !stored {
            return Ok(None);
        }
        r.take((p.last as usize).saturating_mul(8))?;
        let time = |k: u32| {
            let (cycle, times) = clock;
            let k = k as usize;
            if *cycle > NO_CYCLE {
                times.get(k).or(times.last()).copied().unwrap_or(0.0)
            } else {
                times[k % times.len()] + cycle * (k / times.len()) as f64
            }
        };
        let from = p.first.saturating_sub(1);
        let times: Vec<f32> = (from..=p.last).map(|k| time(k) as f32).collect();
        let rising = times.windows(2).all(|t| t[0] < t[1]) && times.iter().all(|t| t.is_finite());
        Ok(rising.then_some(times))
    }

    fn given(
        &self,
        r: &mut Reader,
        p: Option<&Property<'a>>,
    ) -> Result<Option<Given<'a>>, SceneError> {
        let Some(p) = p else {
            return Ok(None);
        };
        if p.kind != COMPOUND {
            return Ok(Some(Given {
                values: *p,
                index: None,
                meta: p.meta,
            }));
        }
        let inner = self.properties(r, p.at)?;
        Ok(find(&inner, ".vals").map(|values| Given {
            values: *values,
            index: find(&inner, ".indices").copied(),
            meta: p.meta,
        }))
    }

    fn spread<const N: usize>(
        &self,
        given: &Given,
        k: u32,
        faces: &Faces,
        rows: &[u32],
        points: usize,
    ) -> Option<Vec<[f32; N]>> {
        let values = self.rows(&given.values, k);
        let order = given.index.map(|p| self.sample(&p, k));
        let order = order.filter(|o| !o.is_empty());
        let count = order.map_or(values.count(N), |o| o.len() / 4);
        let scope = given.meta.split("geoScope=").nth(1);
        let from: &dyn Fn(usize) -> usize = match scope.and_then(|s| s.get(..3)) {
            Some("con") if count > 0 => &|_| 0,
            Some("uni") if count >= faces.count() => &|k| faces.owner(k),
            Some("vtx" | "var") if count >= points => &|k| faces.corners[k] as usize,
            Some("fvr") if count >= rows.len() => &|k| rows[k] as usize,
            _ if count == rows.len() => &|k| rows[k] as usize,
            _ if count == points => &|k| faces.corners[k] as usize,
            _ => return None,
        };
        let each = (0..rows.len()).map(|k| {
            let at = order.map_or(Some(from(k)), |o| Some(index(o, from(k))? as usize));
            at.and_then(|at| values.at(at)).unwrap_or([0.0; N])
        });
        Some(each.collect())
    }

    fn resolve(&self, r: &mut Reader, mut at: Object<'a>) -> Result<Object<'a>, SceneError> {
        for _ in 0..8 {
            let top = self.properties(r, self.child(at.at, 0).unwrap_or(0))?;
            let Some(source) = find(&top, ".instanceSource") else {
                break;
            };
            let path = std::str::from_utf8(self.sample(source, 0)).unwrap_or_default();
            let mut found = Object { at: self.top, ..at };
            for name in path
                .trim_end_matches('\0')
                .split('/')
                .filter(|n| !n.is_empty())
            {
                let inside = self.objects(r, found.at)?;
                let Some(next) = inside.iter().find(|o| o.name == name) else {
                    return Ok(at);
                };
                found = *next;
            }
            at = Object {
                name: at.name,
                ..found
            };
        }
        Ok(at)
    }
}

fn damaged(r: &Reader) -> SceneError {
    r.fail("the file is damaged")
}

fn find<'p, 'a>(of: &'p [Property<'a>], name: &str) -> Option<&'p Property<'a>> {
    of.iter().find(|p| p.name == name)
}

type Painted = (Option<usize>, Vec<usize>);

#[derive(Default)]
struct Made {
    scene: ModelScene,
    tree: Tree,
    clip: Clip,
    start: Option<f32>,
    moving: usize,
    shapes: HashMap<u64, Option<Shape>>,
    materials: HashMap<String, usize>,
}

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let bytes = r.read_file(r.path)?;
    let file = Archive::open(r, &bytes)?;
    let mut made = Made::default();
    let mut stack = Vec::new();
    let mut roots = file.objects(r, file.top)?;
    roots.reverse();
    stack.extend(roots.into_iter().map(|o| (o, None, false)));
    while let Some((object, parent, alone)) = stack.pop() {
        let object = file.resolve(r, object)?;
        let top = file.properties(r, file.child(object.at, 0).unwrap_or(0))?;
        let hidden = find(&top, "visible").filter(|p| p.last == 0);
        if hidden.is_some_and(|p| file.sample(p, 0).first() == Some(&0)) {
            continue;
        }
        let at = match parent {
            Some(parent) if alone && object.is_shape() => parent,
            _ => made.place(r, &file, &object, &top, parent)?,
        };
        if object.is("Camera") {
            made.camera(r, &file, &object, &top, at)?;
        } else if object.is_shape() {
            made.shape(r, &file, &object, &top, at)?;
        } else {
            let mut inside = file.objects(r, object.at)?;
            inside.reverse();
            let alone = inside.len() == 1;
            stack.extend(inside.into_iter().map(|o| (o, Some(at), alone)));
        }
    }
    let Made {
        mut scene,
        tree,
        mut clip,
        start,
        ..
    } = made;
    if scene.meshes.is_empty() && scene.cameras.is_empty() {
        return Err(r.fail("it has no faces"));
    }
    scene.nodes = tree.nodes;
    let start = start.unwrap_or(0.0);
    clip.duration = 0.0;
    for time in clip.channels.iter_mut().flat_map(|c| &mut c.times) {
        *time -= start;
        clip.duration = clip.duration.max(*time);
    }
    if !clip.channels.is_empty() {
        scene.clips.push(clip);
    }
    Ok(scene)
}

impl Made {
    fn moves(&mut self, file: &Archive, p: &Property) {
        let first = file
            .clocks
            .get(p.time as usize)
            .map_or(0.0, |c| c.1[0] as f32);
        self.start = Some(self.start.map_or(first, |s| s.min(first)));
    }

    fn place(
        &mut self,
        r: &mut Reader,
        file: &Archive,
        object: &Object,
        top: &[Property],
        parent: Option<usize>,
    ) -> Result<usize, SceneError> {
        let inside = file.within(r, top, ".xform")?;
        let steps = find(&inside, ".ops").map_or(&[][..], |p| file.sample(p, 0));
        let values = find(&inside, ".vals");
        let at = |r: &mut Reader, k: u32| {
            r.step(0, steps.len() + 1)?;
            let values = values.map_or(&[][..], |p| file.sample(p, k));
            stepped(steps, values).ok_or_else(|| damaged(r))
        };
        let inherits = find(&inside, ".inherits").map(|p| file.sample(p, 0));
        let parent = parent.filter(|_| inherits.is_none_or(|b| b.first() != Some(&0)));
        let rest = at(r, 0)?;
        let made = self.tree.add(r, parent, node(object.name.into(), rest))?;
        if let Some(values) = values {
            if let Some(times) = file.times(r, values)? {
                r.take(times.len().saturating_mul(120))?;
                let from = values.first.saturating_sub(1);
                let mut places = Vec::with_capacity(times.len());
                for k in from..=values.last {
                    places.push(at(r, k)?);
                }
                self.moves(file, values);
                turns(&mut self.clip, made, Interpolation::Linear, &times, &places);
            }
        }
        Ok(made)
    }

    fn camera(
        &mut self,
        r: &mut Reader,
        file: &Archive,
        object: &Object,
        top: &[Property],
        at: usize,
    ) -> Result<(), SceneError> {
        let inside = file.within(r, top, ".geom")?;
        let Some(core) = find(&inside, ".core") else {
            return Ok(());
        };
        let yfov = |k: u32| {
            let [focal, _, _, tall] = file.rows(core, k).at(0).unwrap_or_default();
            let half = tall * 5.0 / focal;
            (half.is_finite() && half > 0.0).then(|| 2.0 * half.atan())
        };
        let Some(rest) = yfov(0) else {
            return Ok(());
        };
        self.scene.cameras.push(Camera {
            name: object.name.into(),
            projection: Projection::Perspective { yfov: rest },
        });
        self.tree.nodes[at].camera = Some(self.scene.cameras.len() - 1);
        if let Some(times) = file.times(r, core)? {
            self.moves(file, core);
            let keys = core.first.saturating_sub(1)..=core.last;
            self.clip.channels.push(Channel {
                node: at,
                path: Path::YFov,
                interpolation: Interpolation::Linear,
                times,
                values: keys.map(|k| yfov(k).unwrap_or(rest)).collect(),
            });
        }
        Ok(())
    }

    fn shape(
        &mut self,
        r: &mut Reader,
        file: &Archive,
        object: &Object,
        top: &[Property],
        at: usize,
    ) -> Result<(), SceneError> {
        if !self.shapes.contains_key(&object.at) {
            let shape = self.mesh(r, file, object, top)?;
            self.shapes.insert(object.at, shape);
        }
        let Some(shape) = self.shapes.get(&object.at).and_then(Option::as_ref) else {
            return Ok(());
        };
        self.tree.nodes[at].mesh = Some(shape.mesh);
        for (k, near) in shape.times.windows(2).enumerate() {
            r.take(120)?;
            let after = shape.times.get(k + 2);
            let times: Vec<f32> = near.iter().chain(after).copied().collect();
            self.clip.channels.push(Channel {
                node: at,
                path: Path::Weight(k as u16),
                interpolation: Interpolation::Linear,
                values: [0.0, 1.0, 0.0][..times.len()].to_vec(),
                times,
            });
        }
        Ok(())
    }

    fn mesh(
        &mut self,
        r: &mut Reader,
        file: &Archive,
        object: &Object,
        top: &[Property],
    ) -> Result<Option<Shape>, SceneError> {
        let inside = file.within(r, top, ".geom")?;
        let (Some(place), Some(order), Some(sizes)) = (
            find(&inside, "P"),
            find(&inside, ".faceIndices"),
            find(&inside, ".faceCounts"),
        ) else {
            return Ok(None);
        };
        let points = |r: &mut Reader, k: u32| {
            let rows = file.rows(place, k);
            r.take(rows.count(3).saturating_mul(12))?;
            let all = (0..rows.count(3)).map_while(|k| rows.at(k));
            Ok::<Vec<[f32; 3]>, SceneError>(all.collect())
        };
        let rest = points(r, 0)?;
        let (order_now, sizes_now) = (file.sample(order, 0), file.sample(sizes, 0));
        let total = order_now.len() / 4;
        r.take(total.saturating_mul(CORNER_BYTES))?;
        r.take(sizes_now.len().saturating_mul(4))?;
        let sizes_now: Vec<u32> = (0..).map_while(|k| index(sizes_now, k)).collect();
        let mut rows = Vec::with_capacity(total);
        let mut end = 0u32;
        for &size in &sizes_now {
            let start = end;
            end = start.checked_add(size).ok_or_else(|| damaged(r))?;
            if end as usize > total {
                return Err(damaged(r));
            }
            rows.extend((start..end).rev());
        }
        let corners = rows
            .iter()
            .map(|&row| index(order_now, row as usize).unwrap_or(u32::MAX));
        let mut faces = Faces::new(r, &rest, sizes_now, corners.collect())?;

        let normals = file.given(r, find(&inside, "N"))?;
        let up = |faces: &Faces, points: &[[f32; 3]], k: u32| {
            let given = normals.as_ref();
            let given = given.and_then(|n| file.spread::<3>(n, k, faces, &rows, rest.len()));
            match given {
                Some(given) => given
                    .into_iter()
                    .map(|n| Vec3::from(n).normalize_or(Vec3::Y).to_array())
                    .collect(),
                None => faces.shade(points, true),
            }
        };
        faces.normals = up(&faces, &rest, 0);
        if let Some(uv) = file.given(r, find(&inside, "uv"))? {
            let uv = file.spread::<2>(&uv, 0, &faces, &rows, rest.len());
            faces.uv0 = uv.unwrap_or_default();
            faces.uv0.iter_mut().for_each(|uv| uv[1] = 1.0 - uv[1]);
        }
        let more = file.within(r, &inside, ".arbGeomParams")?;
        let colour = more.iter().find(|p| p.meta.contains("interpretation=rgb"));
        if let Some(colour) = file.given(r, colour)? {
            faces.colours = if colour.values.extent == 4 {
                file.spread(&colour, 0, &faces, &rows, rest.len())
            } else {
                let three = file.spread::<3>(&colour, 0, &faces, &rows, rest.len());
                three.map(|c| c.iter().map(|&[r, g, b]| [r, g, b, 1.0]).collect())
            }
            .unwrap_or_default();
            for [r, g, b, _] in &mut faces.colours {
                [*r, *g, *b] = [linear(*r), linear(*g), linear(*b)];
            }
        }

        let steady = order.last == 0 && sizes.last == 0;
        let mut times = match file.times(r, place)? {
            Some(times) if steady => times,
            _ => Vec::new(),
        };
        times.truncate(usize::from(u16::MAX));
        let from = place.first.saturating_sub(1);
        let samples: Vec<u32> = (from + 1..=place.last)
            .take(times.len().saturating_sub(1))
            .collect();
        if samples
            .iter()
            .any(|&k| file.rows(place, k).count(3) != rest.len())
        {
            times.clear();
        }
        let samples = if times.is_empty() {
            &[][..]
        } else {
            &samples[..]
        };
        r.step(0, rows.len().saturating_mul(samples.len()))?;
        if normals
            .as_ref()
            .is_some_and(|n| n.values.last > 0 || n.index.is_some_and(|i| i.last > 0))
        {
            faces.moving = vec![0; rows.len()];
            for &k in samples {
                r.check()?;
                let turned = up(&faces, &rest, k);
                for (seam, turned) in faces.moving.iter_mut().zip(turned) {
                    let mut h = DefaultHasher::new();
                    (*seam, turned.map(f32::to_bits)).hash(&mut h);
                    *seam = h.finish();
                }
            }
        }

        let mut made = Vec::new();
        for (material, list) in self.painted(r, file, object, faces.count())? {
            made.push(faces.primitive(r, list, material)?);
        }
        let moving: usize = made.iter().map(|m| m.1.len()).sum();
        let moving = moving.saturating_mul(24).saturating_mul(samples.len());
        let samples = if self.moving.saturating_add(moving) > MOST_MOVING {
            times.clear();
            &[][..]
        } else {
            self.moving += moving;
            r.take(moving)?;
            samples
        };
        for &k in samples {
            let now = points(r, k)?;
            let turned = up(&faces, &now, k);
            for (p, from) in &mut made {
                let less = |a: [f32; 3], b: [f32; 3]| (Vec3::from(a) - Vec3::from(b)).to_array();
                let moved = |&c: &u32| {
                    let v = faces.corners[c as usize] as usize;
                    less(now[v], rest[v])
                };
                let turn = |&c: &u32| less(turned[c as usize], faces.normals[c as usize]);
                p.morph_targets.push(MorphTarget {
                    positions: from.iter().map(moved).collect(),
                    normals: from.iter().map(turn).collect(),
                    ..MorphTarget::default()
                });
            }
        }
        if !times.is_empty() {
            self.moves(file, place);
        }
        self.scene.meshes.push(Mesh {
            name: object.name.into(),
            primitives: made.into_iter().map(|m| m.0).collect(),
            ..Mesh::default()
        });
        Ok(Some(Shape {
            mesh: self.scene.meshes.len() - 1,
            times,
        }))
    }

    fn painted(
        &mut self,
        r: &mut Reader,
        file: &Archive,
        object: &Object,
        count: usize,
    ) -> Result<Vec<Painted>, SceneError> {
        r.take(count.saturating_mul(16))?;
        let mut owner = vec![0; count];
        let mut lists = vec![(None, Vec::new())];
        for set in file.objects(r, object.at)? {
            if !set.is("FaceSet") {
                continue;
            }
            let top = file.properties(r, file.child(set.at, 0).unwrap_or(0))?;
            let inside = file.within(r, &top, ".faceset")?;
            let faces = find(&inside, ".faces").map_or(&[][..], |p| file.sample(p, 0));
            r.step(0, faces.len())?;
            for face in (0..).map_while(|k| index(faces, k)) {
                if let Some(owner) = owner.get_mut(face as usize) {
                    *owner = lists.len();
                }
            }
            let materials = &mut self.scene.materials;
            let material = *self.materials.entry(set.name.into()).or_insert_with(|| {
                materials.push(Material {
                    name: set.name.into(),
                    base_colour: [0.8, 0.8, 0.8, 1.0],
                    metallic: 0.0,
                    roughness: 0.5,
                    double_sided: true,
                    ..Material::default()
                });
                materials.len() - 1
            });
            lists.push((Some(material), Vec::new()));
        }
        for (face, owner) in owner.into_iter().enumerate() {
            lists[owner].1.push(face);
        }
        lists.retain(|l| !l.1.is_empty());
        Ok(lists)
    }
}

fn stepped(steps: &[u8], values: &[u8]) -> Option<Mat4> {
    let mut values = Bytes(values);
    let mut m = DMat4::IDENTITY;
    for step in steps {
        let mut three = || {
            Some(DVec3::new(
                values.float()?,
                values.float()?,
                values.float()?,
            ))
        };
        m *= match step >> 4 {
            0 => DMat4::from_scale(three()?),
            1 => DMat4::from_translation(three()?),
            2 => {
                let axis = three()?.normalize_or(DVec3::Z);
                DMat4::from_quat(DQuat::from_axis_angle(axis, values.float()?.to_radians()))
            }
            3 => {
                let mut all = [0.0; 16];
                for slot in &mut all {
                    *slot = values.float()?;
                }
                DMat4::from_cols_array(&all)
            }
            4 => DMat4::from_rotation_x(values.float()?.to_radians()),
            5 => DMat4::from_rotation_y(values.float()?.to_radians()),
            6 => DMat4::from_rotation_z(values.float()?.to_radians()),
            _ => return None,
        };
    }
    Some(m.as_mat4()).filter(Mat4::is_finite)
}
