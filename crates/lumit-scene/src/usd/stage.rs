use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::layer::{Clock, Held, Join, Layer, Link, Prop, Spec, Value, JOINS};
use super::package::{Bytes, Package};
use super::{binary, package, text};
use crate::files::{find, relative, Reader};
use crate::SceneError;

const DEEPEST: usize = 256;
const VARIANT: u8 = 2;
const LAST: u8 = 9;
const NODE_WORK: usize = 2048;
const FIRST_TILE: &str = "1001";

struct Opened {
    layer: Rc<Layer>,
    file: PathBuf,
    inside: Option<String>,
}

pub(super) struct Stage {
    layers: Vec<Opened>,
    opened: HashMap<(PathBuf, String), Option<usize>>,
    packages: HashMap<PathBuf, Option<Rc<Package>>>,
    stacks: HashMap<usize, Rc<Vec<(usize, Clock)>>>,
    prims: HashMap<String, Option<Rc<Prim>>>,
    pub files: Vec<PathBuf>,
}

#[derive(Clone)]
struct Opinion {
    layer: usize,
    held: Rc<Layer>,
    spec: usize,
    clock: Clock,
}

#[derive(Clone)]
struct Node {
    rank: Vec<(u8, usize, usize)>,
    stack: usize,
    at: String,
    from: Rc<str>,
    to: Rc<str>,
    opinions: Vec<Opinion>,
}

pub(super) struct Prim {
    pub path: String,
    deep: usize,
    nodes: Vec<Node>,
}

pub(super) struct Attr<'a> {
    prop: &'a Prop,
    layer: &'a Layer,
    clock: Clock,
    from: usize,
}

fn told(r: &mut Reader, error: SceneError, named: &str) -> Result<(), SceneError> {
    match error {
        SceneError::Read { .. } => r.miss(named),
        other => Err(other),
    }
}

impl Stage {
    pub fn open(r: &mut Reader) -> Result<Self, SceneError> {
        let mut stage = Self {
            layers: Vec::new(),
            opened: HashMap::new(),
            packages: HashMap::new(),
            stacks: HashMap::new(),
            prims: HashMap::new(),
            files: Vec::new(),
        };
        let bytes: Bytes = r.read_file(r.path)?.into();
        let file = r.path.to_path_buf();
        if bytes.starts_with(package::MAGIC) {
            let package = Package::open(r, bytes)?;
            let first = package.first().and_then(|name| package.find("", name));
            let Some((name, bytes)) = first else {
                return Err(r.fail("the file is damaged"));
            };
            let name = name.to_owned();
            stage.packages.insert(file.clone(), Some(Rc::new(package)));
            stage.add(r, bytes, file, Some(name))?;
        } else {
            stage.add(r, bytes, file, None)?;
        }
        Ok(stage)
    }

    pub fn root(&self) -> &Layer {
        &self.layers[0].layer
    }

    fn add(
        &mut self,
        r: &mut Reader,
        bytes: Bytes,
        file: PathBuf,
        inside: Option<String>,
    ) -> Result<usize, SceneError> {
        let layer = if bytes.starts_with(binary::MAGIC) {
            binary::read(r, bytes)?
        } else if bytes.starts_with(b"#usda") || bytes.starts_with(b"#sdf") {
            text::read(r, &bytes)?
        } else {
            return Err(r.fail("the file is damaged"));
        };
        let key = (file.clone(), inside.clone().unwrap_or_default());
        self.opened.insert(key, Some(self.layers.len()));
        self.layers.push(Opened {
            layer: Rc::new(layer),
            file,
            inside,
        });
        Ok(self.layers.len() - 1)
    }

    fn place(
        &mut self,
        r: &mut Reader,
        from: usize,
        asset: &str,
    ) -> Result<Option<(PathBuf, Option<String>)>, SceneError> {
        let Opened { file, inside, .. } = &self.layers[from];
        let (named, inner) = match asset.strip_suffix(']').and_then(|a| a.split_once('[')) {
            Some((named, inner)) => (named, Some(inner)),
            None => (asset, None),
        };
        let file = match inside {
            Some(beside) => {
                let package = self.packages.get(file).and_then(Option::as_ref);
                let found = package.and_then(|p| p.find(beside, named));
                return Ok(found.map(|(name, _)| (file.clone(), Some(name.into()))));
            }
            None => find(file.parent().unwrap_or(Path::new("")), relative(named)),
        };
        let Some(file) = file else {
            return Ok(None);
        };
        let zipped = file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("usdz"));
        if !zipped && inner.is_none() {
            return Ok(Some((file, None)));
        }
        if !self.packages.contains_key(&file) {
            let bytes = self.load(r, &file)?;
            let package = bytes.map(|bytes| Package::open(r, bytes)).transpose()?;
            self.packages.insert(file.clone(), package.map(Rc::new));
        }
        let package = self.packages.get(&file).and_then(Option::as_ref);
        let name = package.and_then(|p| Some(p.find("", inner.or(p.first())?)?.0.to_owned()));
        Ok(name.map(|name| (file, Some(name))))
    }

    fn load(&mut self, r: &mut Reader, file: &Path) -> Result<Option<Bytes>, SceneError> {
        self.files.push(file.to_path_buf());
        r.read_file(file).map(|bytes| Some(bytes.into()))
    }

    pub fn fetch(
        &mut self,
        r: &mut Reader,
        from: usize,
        asset: &str,
    ) -> Result<Option<Bytes>, SceneError> {
        let asset = asset.replace("<UDIM>", FIRST_TILE);
        let found = match self.place(r, from, &asset) {
            Ok(Some((file, None))) => self.load(r, &file),
            Ok(Some((file, Some(inside)))) => {
                let package = self.packages.get(&file).and_then(Option::as_ref);
                Ok(package.and_then(|p| p.find("", &inside)).map(|f| f.1))
            }
            Ok(None) => Ok(None),
            Err(e) => Err(e),
        };
        match found {
            Ok(Some(bytes)) => return Ok(Some(bytes)),
            Ok(None) => r.miss(&asset)?,
            Err(e) => told(r, e, &asset)?,
        }
        Ok(None)
    }

    fn linked(
        &mut self,
        r: &mut Reader,
        from: usize,
        asset: &str,
    ) -> Result<Option<usize>, SceneError> {
        let place = match self.place(r, from, asset) {
            Ok(place) => place,
            Err(e) => return told(r, e, asset).map(|()| None),
        };
        let Some((file, inside)) = place else {
            r.miss(asset)?;
            return Ok(None);
        };
        let key = (file.clone(), inside.clone().unwrap_or_default());
        if let Some(&known) = self.opened.get(&key) {
            return Ok(known);
        }
        let bytes = match &inside {
            Some(inside) => {
                let package = self.packages.get(&file).and_then(Option::as_ref);
                Ok(package.and_then(|p| p.find("", inside)).map(|f| f.1))
            }
            None => self.load(r, &file),
        };
        self.opened.insert(key, None);
        let made = match bytes {
            Ok(Some(bytes)) => self.add(r, bytes, file, inside),
            Ok(None) => return Ok(None),
            Err(e) => Err(e),
        };
        match made {
            Ok(made) => Ok(Some(made)),
            Err(e) => told(r, e, asset).map(|()| None),
        }
    }

    fn stack(&mut self, r: &mut Reader, top: usize) -> Result<Rc<Vec<(usize, Clock)>>, SceneError> {
        if let Some(stack) = self.stacks.get(&top) {
            return Ok(stack.clone());
        }
        let mut stack: Vec<(usize, Clock)> = Vec::new();
        let mut left = vec![(top, Clock::default())];
        while let Some((at, clock)) = left.pop() {
            r.step(1, 0)?;
            if stack.iter().any(|s| s.0 == at) {
                continue;
            }
            stack.push((at, clock));
            let layer = self.layers[at].layer.clone();
            for (asset, inner) in layer.under.iter().rev().filter(|u| !u.0.is_empty()) {
                if let Some(under) = self.linked(r, at, asset)? {
                    let rate = self.rates(at, under);
                    left.push((under, rate.under(*inner).under(clock)));
                }
            }
        }
        let stack = Rc::new(stack);
        self.stacks.insert(top, stack.clone());
        Ok(stack)
    }

    fn rates(&self, outer: usize, inner: usize) -> Clock {
        let rate = |k: usize| self.layers[k].layer.rate.unwrap_or(super::RATE);
        Clock::new(0.0, rate(outer) / rate(inner))
    }

    pub fn prim(&mut self, r: &mut Reader, path: &str) -> Result<Option<Rc<Prim>>, SceneError> {
        if let Some(found) = self.prims.get(path) {
            return Ok(found.clone());
        }
        let mut at = 0;
        let mut above = None;
        while at <= path.len() {
            let next = path[at..].find('/').map_or(path.len(), |n| at + n);
            let here = &path[..next];
            let made = match self.prims.get(here) {
                Some(found) => found.clone(),
                None => {
                    r.take(256 + here.len() * 2)?;
                    let made = self.compose(r, here, &path[at..next], above.as_deref())?;
                    let made = made.map(Rc::new);
                    self.prims.insert(here.into(), made.clone());
                    made
                }
            };
            if made.is_none() {
                return Ok(None);
            }
            above = made;
            at = next + 1;
        }
        Ok(above)
    }

    fn compose(
        &mut self,
        r: &mut Reader,
        path: &str,
        name: &str,
        above: Option<&Prim>,
    ) -> Result<Option<Prim>, SceneError> {
        let deep = above.map_or(0, |p| p.deep + 1);
        if deep > DEEPEST {
            return Err(r.too_large());
        }
        let mut nodes = match above {
            Some(above) => above.nodes.iter().map(|n| n.child(name)).collect(),
            None => {
                let stack = self.stack(r, 0)?;
                vec![self.node(Vec::new(), &stack, "", "", Clock::default())]
            }
        };
        if nodes.iter().all(|n| n.opinions.is_empty()) {
            return Ok(None);
        }
        r.step(1, 0)?;
        let mut chosen: HashMap<String, Option<String>> = HashMap::new();
        let (mut joined, mut varied) = (0, 0);
        while varied < nodes.len() {
            while joined < nodes.len() {
                let node = nodes[joined].clone();
                r.step(0, NODE_WORK)?;
                r.take(200 + node.at.len() + node.opinions.len() * 40)?;
                self.join(r, &node, deep, path, &mut nodes)?;
                joined += 1;
            }
            let node = nodes[varied].clone();
            varied += 1;
            let mut done: Vec<&str> = Vec::new();
            for (set, ..) in node.specs().flat_map(|(_, s)| &s.sets) {
                if done.contains(&set.as_str()) {
                    continue;
                }
                r.step(0, nodes.len())?;
                done.push(set);
                let choice = chosen.entry(set.clone()).or_insert_with(|| {
                    let mut order: Vec<&Node> = nodes.iter().collect();
                    order.sort_by(|a, b| a.rank.cmp(&b.rank));
                    let mut all = order.iter().flat_map(|n| n.specs());
                    all.find_map(|(_, s)| {
                        s.chosen.iter().find(|c| c.0 == *set).map(|c| c.1.clone())
                    })
                });
                let Some(choice) = choice else {
                    continue;
                };
                let mut made = node.clone();
                made.rank.push((VARIANT, usize::MAX - deep, done.len()));
                made.opinions.clear();
                for (o, spec) in node.specs() {
                    let found = spec.sets.iter().find(|s| s.0 == *set && s.1 == *choice);
                    made.opinions.extend(found.map(|s| Opinion {
                        spec: s.2,
                        ..o.clone()
                    }));
                }
                if !made.opinions.is_empty() {
                    nodes.push(made);
                }
            }
        }
        nodes.sort_by(|a, b| a.rank.cmp(&b.rank));
        Ok(Some(Prim {
            path: path.into(),
            deep,
            nodes,
        }))
    }

    fn join(
        &mut self,
        r: &mut Reader,
        node: &Node,
        deep: usize,
        path: &str,
        nodes: &mut Vec<Node>,
    ) -> Result<(), SceneError> {
        for (k, (join, _)) in JOINS.iter().enumerate() {
            let mut links: Vec<(usize, Link)> = Vec::new();
            for (n, (_, spec)) in node.specs().enumerate().rev() {
                spec.joins[k].over(n, &mut links);
            }
            for (index, (by, link)) in links.into_iter().enumerate() {
                let by = &node.opinions[by];
                let mut clock = link.clock.under(by.clock);
                let top = if link.asset.is_empty() {
                    node.stack
                } else {
                    let Some(top) = self.linked(r, by.layer, &link.asset)? else {
                        continue;
                    };
                    clock = self.rates(by.layer, top).under(clock);
                    top
                };
                let mut target = link.path;
                if target.is_empty() {
                    let main = &self.layers[top].layer.main;
                    if main.is_empty() {
                        continue;
                    }
                    target = format!("/{}", main.trim_start_matches('/'));
                }
                let class = matches!(join, Join::Inherit | Join::Specialise);
                let implied = node.mapped(&target);
                let implied = (class && (node.stack != 0 || implied != target)).then_some((
                    0,
                    implied,
                    Vec::new(),
                    Clock::default(),
                ));
                let direct = (top, target, node.rank.clone(), clock);
                for (top, target, mut rank, clock) in std::iter::once(direct).chain(implied) {
                    let known = |n: &Node| {
                        let rest = n.at.strip_prefix(&target);
                        n.stack == top && rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
                    };
                    r.step(0, nodes.len())?;
                    if nodes.iter().any(known) {
                        continue;
                    }
                    let stack = self.stack(r, top)?;
                    let kind = match join {
                        Join::Inherit => 1,
                        Join::Reference => 3,
                        Join::Payload => 4,
                        Join::Specialise => {
                            rank.insert(0, (LAST, 0, 0));
                            5
                        }
                    };
                    rank.push((kind, usize::MAX - deep, index));
                    let made = self.node(rank, &stack, &target, path, clock);
                    if !made.opinions.is_empty() {
                        nodes.push(made);
                    }
                }
            }
        }
        Ok(())
    }

    fn node(
        &self,
        rank: Vec<(u8, usize, usize)>,
        stack: &[(usize, Clock)],
        at: &str,
        to: &str,
        clock: Clock,
    ) -> Node {
        let opinions = stack.iter().filter_map(|&(k, under)| {
            let layer = &self.layers[k].layer;
            Some(Opinion {
                layer: k,
                spec: layer.find(at)?,
                held: layer.clone(),
                clock: under.under(clock),
            })
        });
        Node {
            rank,
            stack: stack.first().map_or(0, |s| s.0),
            at: at.into(),
            from: at.into(),
            to: to.into(),
            opinions: opinions.collect(),
        }
    }
}

impl Node {
    fn child(&self, name: &str) -> Self {
        let opinions = self.opinions.iter().filter_map(|o| {
            Some(Opinion {
                spec: o.held.child(o.spec, name)?,
                ..o.clone()
            })
        });
        Self {
            at: format!("{}/{name}", self.at),
            opinions: opinions.collect(),
            ..self.clone()
        }
    }

    fn specs(&self) -> impl DoubleEndedIterator<Item = (&Opinion, &Spec)> + ExactSizeIterator {
        self.opinions.iter().map(|o| (o, &o.held.specs[o.spec]))
    }

    fn mapped(&self, path: &str) -> String {
        match path.strip_prefix(&*self.from) {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '.']) => {
                format!("{}{rest}", self.to)
            }
            _ => path.into(),
        }
    }
}

impl Prim {
    fn specs(&self) -> impl Iterator<Item = (&Node, &Opinion, &Spec)> {
        let all = self.nodes.iter();
        all.flat_map(|n| n.specs().map(move |(o, s)| (n, o, s)))
    }

    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    pub fn kind(&self) -> &str {
        let mut kinds = self.specs().map(|s| s.2.kind.as_str());
        kinds.find(|k| !k.is_empty()).unwrap_or_default()
    }

    pub fn shown(&self) -> bool {
        let active = self.specs().find_map(|s| s.2.active);
        let defined = self.specs().find(|s| s.2.defined);
        active != Some(false) && defined.is_some_and(|s| !s.2.class)
    }

    pub fn key(&self) -> Vec<(usize, usize)> {
        self.specs().map(|(_, o, _)| (o.layer, o.spec)).collect()
    }

    pub fn inside(&self) -> Vec<&str> {
        let mut names = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for node in self.nodes.iter().rev() {
            for (o, spec) in node.specs().rev() {
                let inside = spec.inside.iter().map(|&k| o.held.specs[k].name.as_str());
                names.extend(inside.filter(|n| seen.insert(*n)));
            }
        }
        names
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        let props = self.specs().flat_map(|s| s.2.props.keys());
        props.map(String::as_str)
    }

    pub fn attr(&self, name: &str) -> Option<Attr<'_>> {
        self.specs().find_map(|(_, o, spec)| {
            let prop = spec.props.get(name)?;
            let some = prop.value.is_some() || !prop.samples.is_empty();
            some.then_some(Attr {
                prop,
                layer: &o.held,
                clock: o.clock,
                from: o.layer,
            })
        })
    }

    pub fn told<T>(&self, name: &str, what: impl Fn(&Prop) -> Option<T>) -> Option<T> {
        let mut all = self.specs().filter_map(|s| s.2.props.get(name));
        all.find_map(what)
    }

    pub fn targets(&self, name: &str) -> Vec<String> {
        let mut all = self.specs();
        let found = all.find_map(|(node, _, spec)| {
            let targets = spec.props.get(name)?.targets.as_ref()?;
            Some(targets.iter().map(|t| node.mapped(t)).collect())
        });
        found.unwrap_or_default()
    }
}

impl Attr<'_> {
    pub fn from(&self) -> usize {
        self.from
    }

    pub fn times(&self) -> impl Iterator<Item = f64> + '_ {
        let moving = self.prop.samples.len() > 1;
        let samples = self.prop.samples.iter().filter(move |_| moving);
        samples.map(|s| self.clock.at(s.0))
    }

    pub fn at(
        &self,
        r: &mut Reader,
        time: f64,
        turning: bool,
    ) -> Result<Option<Value>, SceneError> {
        let samples = &self.prop.samples;
        let read = |r: &mut Reader, held: &Held| {
            let value = self.layer.value(r, held)?;
            Ok(value.filter(|v| !matches!(v, Value::Blocked)))
        };
        if samples.is_empty() {
            return match &self.prop.value {
                Some(held) => read(r, held),
                None => Ok(None),
            };
        }
        let time = self.clock.back(time);
        let after = samples.partition_point(|s| s.0 <= time);
        let before = after.saturating_sub(1);
        let first = read(r, &samples[before].1)?;
        let (Some(value), Some(next)) = (&first, samples.get(after)) else {
            return Ok(first);
        };
        let share = (time - samples[before].0) / (next.0 - samples[before].0);
        if share <= 0.0 || !share.is_finite() {
            return Ok(first);
        }
        Ok(match read(r, &next.1)? {
            Some(next) => Some(value.blend(&next, share, turning)),
            None => first,
        })
    }
}
