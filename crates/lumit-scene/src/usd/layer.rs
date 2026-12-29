use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use glam::{DQuat, DVec4};

use super::binary::Packed;
use crate::files::Reader;
use crate::SceneError;

const LONGEST_NAME: usize = 4096;

#[derive(Clone, Debug)]
pub(super) enum Value {
    Blocked,
    Numbers(Rc<Vec<f64>>),
    Floats(Rc<Vec<f32>>),
    Whole(Rc<Vec<i32>>),
    Words(Rc<Vec<String>>),
}

impl Value {
    fn len(&self) -> usize {
        match self {
            Self::Blocked => 0,
            Self::Numbers(v) => v.len(),
            Self::Floats(v) => v.len(),
            Self::Whole(v) => v.len(),
            Self::Words(v) => v.len(),
        }
    }

    pub fn numbers(&self) -> Vec<f64> {
        match self {
            Self::Numbers(v) => v.to_vec(),
            Self::Floats(v) => v.iter().map(|&v| v.into()).collect(),
            Self::Whole(v) => v.iter().map(|&v| v.into()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn floats(&self) -> Rc<Vec<f32>> {
        match self {
            Self::Floats(v) => v.clone(),
            Self::Numbers(v) => Rc::new(v.iter().map(|&v| v as f32).collect()),
            Self::Whole(v) => Rc::new(v.iter().map(|&v| v as f32).collect()),
            _ => Rc::default(),
        }
    }

    pub fn whole(&self) -> Rc<Vec<i32>> {
        match self {
            Self::Whole(v) => v.clone(),
            Self::Numbers(v) => Rc::new(v.iter().map(|&v| v as i32).collect()),
            Self::Floats(v) => Rc::new(v.iter().map(|&v| v as i32).collect()),
            _ => Rc::default(),
        }
    }

    pub fn words(&self) -> Rc<Vec<String>> {
        match self {
            Self::Words(v) => v.clone(),
            _ => Rc::default(),
        }
    }

    pub fn blend(&self, after: &Self, share: f64, turning: bool) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * share;
        match (self, after) {
            _ if turning => Self::Numbers(Rc::new(arc(&self.numbers(), &after.numbers(), share))),
            (Self::Numbers(a), Self::Numbers(b)) if a.len() == b.len() => {
                let mixed = a.iter().zip(b.iter()).map(|(&a, &b)| mix(a, b));
                Self::Numbers(Rc::new(mixed.collect()))
            }
            (Self::Floats(a), Self::Floats(b)) if a.len() == b.len() => {
                let mixed = a.iter().zip(b.iter());
                let mixed = mixed.map(|(&a, &b)| mix(a.into(), b.into()) as f32);
                Self::Floats(Rc::new(mixed.collect()))
            }
            _ => self.clone(),
        }
    }
}

fn arc(from: &[f64], to: &[f64], share: f64) -> Vec<f64> {
    if from.len() != to.len() {
        return from.to_vec();
    }
    let pairs = from.as_chunks::<4>().0.iter().zip(to.as_chunks::<4>().0);
    let turned = pairs.flat_map(|(&a, &b)| {
        let [a, b] = [a, b].map(|q| DQuat::from_vec4(DVec4::from(q).normalize_or(DVec4::X)));
        a.slerp(b, share).to_array()
    });
    turned.collect()
}

#[derive(Clone, Debug)]
pub(super) enum Held {
    Ready(Value),
    Packed(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Link {
    pub asset: String,
    pub path: String,
    pub clock: Clock,
}

impl Link {
    fn work(&self) -> usize {
        1 + (self.asset.len() + self.path.len()) / 16
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clock {
    pub offset: f64,
    pub scale: f64,
}

impl Eq for Clock {}

impl Hash for Clock {
    fn hash<H: Hasher>(&self, h: &mut H) {
        [self.offset, self.scale]
            .map(|n| (n + 0.0).to_bits())
            .hash(h);
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            offset: 0.0,
            scale: 1.0,
        }
    }
}

impl Clock {
    pub fn new(offset: f64, scale: f64) -> Self {
        if offset.is_finite() && scale.is_finite() && scale > 0.0 {
            Self { offset, scale }
        } else {
            Self::default()
        }
    }

    pub fn at(self, time: f64) -> f64 {
        time * self.scale + self.offset
    }

    pub fn back(self, time: f64) -> f64 {
        (time - self.offset) / self.scale
    }

    pub fn under(self, outer: Self) -> Self {
        Self::new(outer.at(self.offset), self.scale * outer.scale)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Edit {
    Whole,
    First,
    Last,
    Gone,
    Order,
}

#[derive(Clone, Default)]
pub(super) struct List {
    pub whole: bool,
    pub first: Vec<Link>,
    pub last: Vec<Link>,
    pub gone: Vec<Link>,
}

impl List {
    pub fn add(&mut self, edit: Edit, links: Vec<Link>) {
        match edit {
            Edit::Whole => {
                *self = Self {
                    whole: true,
                    last: links,
                    ..Self::default()
                }
            }
            Edit::First => self.first = links,
            Edit::Last => self.last.extend(links),
            Edit::Gone => self.gone = links,
            Edit::Order => {}
        }
    }

    pub fn over(
        &self,
        r: &mut Reader,
        weaker: &mut Vec<(usize, Link)>,
        kept: impl Fn(&Link) -> (usize, Link),
    ) -> Result<(), SceneError> {
        if self.whole {
            weaker.clear();
        }
        let [gone, first, last] = [&self.gone, &self.first, &self.last]
            .map(|list| list.iter().map(&kept).collect::<Vec<_>>());
        let mine = || gone.iter().chain(&first).chain(&last);
        r.step(0, mine().chain(&*weaker).map(|l| l.1.work()).sum())?;
        if !weaker.is_empty() {
            let mine: HashSet<&Link> = mine().map(|l| &l.1).collect();
            weaker.retain(|w| !mine.contains(&w.1));
        }
        weaker.splice(0..0, first);
        weaker.extend(last);
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Join {
    Inherit,
    Reference,
    Payload,
    Specialise,
}

pub(super) const JOINS: [(Join, &str); 4] = [
    (Join::Inherit, "inheritPaths"),
    (Join::Reference, "references"),
    (Join::Payload, "payload"),
    (Join::Specialise, "specializes"),
];

#[derive(Default)]
pub(super) struct Prop {
    pub kind: String,
    pub value: Option<Held>,
    pub samples: Vec<(f64, Held)>,
    pub targets: Option<List>,
    pub spread: String,
}

#[derive(Default)]
pub(super) struct Spec {
    pub name: String,
    pub given: bool,
    pub defined: bool,
    pub class: bool,
    pub kind: String,
    pub active: Option<bool>,
    pub joins: [List; 4],
    pub chosen: Vec<(String, String)>,
    pub sets: Vec<(String, String, usize)>,
    pub inside: Vec<usize>,
    pub props: HashMap<String, Prop>,
}

#[derive(Default)]
pub(super) struct Layer {
    pub specs: Vec<Spec>,
    found: HashMap<(usize, String), usize>,
    pub main: String,
    pub up: String,
    pub metres: Option<f64>,
    pub rate: Option<f64>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub under: Vec<(String, Clock)>,
    pub packed: Option<Packed>,
}

impl Layer {
    pub fn new() -> Self {
        Self {
            specs: vec![Spec {
                given: true,
                ..Spec::default()
            }],
            ..Self::default()
        }
    }

    pub fn child(&self, of: usize, name: &str) -> Option<usize> {
        let at = *self.found.get(&(of, name.to_owned()))?;
        Some(at).filter(|&at| self.specs[at].given)
    }

    pub fn find(&self, path: &str) -> Option<usize> {
        let mut names = path.split('/').filter(|n| !n.is_empty());
        names.try_fold(0, |at, name| self.child(at, name))
    }

    pub fn make(&mut self, r: &mut Reader, of: usize, name: &str) -> Result<usize, SceneError> {
        if name.len() > LONGEST_NAME {
            return Err(r.too_large());
        }
        if let Some(&at) = self.found.get(&(of, name.to_owned())) {
            return Ok(at);
        }
        r.take(512 + name.len() * 2)?;
        let at = self.specs.len();
        self.specs.push(Spec {
            name: name.to_owned(),
            ..Spec::default()
        });
        self.found.insert((of, name.to_owned()), at);
        let set = name.strip_prefix('{').and_then(|n| n.strip_suffix('}'));
        match set.and_then(|n| n.split_once('=')) {
            Some((set, variant)) => self.specs[of].sets.push((set.into(), variant.into(), at)),
            None => self.specs[of].inside.push(at),
        }
        Ok(at)
    }

    pub fn beneath(&mut self, k: usize) -> &mut (String, Clock) {
        if k >= self.under.len() {
            self.under.resize_with(k + 1, Default::default);
        }
        &mut self.under[k]
    }

    pub fn prop(&mut self, r: &mut Reader, of: usize, name: &str) -> Result<&mut Prop, SceneError> {
        if name.len() > LONGEST_NAME {
            return Err(r.too_large());
        }
        r.take(256 + name.len())?;
        Ok(self.specs[of].props.entry(name.to_owned()).or_default())
    }

    pub fn value(&self, r: &mut Reader, held: &Held) -> Result<Option<Value>, SceneError> {
        match (held, &self.packed) {
            (Held::Ready(value), _) => {
                r.step(0, value.len())?;
                Ok(Some(value.clone()))
            }
            (Held::Packed(rep), Some(packed)) => packed.value(r, *rep),
            _ => Ok(None),
        }
    }

    pub fn tell(&mut self, name: &str, value: &Value) {
        let number = || value.numbers().first().copied().filter(|n| n.is_finite());
        let word = || value.words().first().cloned().unwrap_or_default();
        match name {
            "defaultPrim" => self.main = word(),
            "upAxis" => self.up = word(),
            "metersPerUnit" => self.metres = number().filter(|&n| n > 0.0),
            "timeCodesPerSecond" => self.rate = number().filter(|&n| n > 0.0),
            "framesPerSecond" if self.rate.is_none() => self.rate = number().filter(|&n| n > 0.0),
            "startTimeCode" => self.start = number(),
            "endTimeCode" => self.end = number(),
            _ => {}
        }
    }
}
