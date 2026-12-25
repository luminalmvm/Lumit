use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use lumit_core::group::retime::On;
use lumit_core::model::{CameraPose, Composition, Document, MotionBlur};
use uuid::Uuid;

use crate::decode::CompLayerPixels;
use crate::draw::{CompLayerDraw, ShutterSample};

type Sample = (Vec<CompLayerDraw>, Option<CameraPose>);

const STEPS_A_SECOND: f64 = 1e9;

thread_local! {
    static BUILT: RefCell<Option<Vec<Built>>> = const { RefCell::new(None) };
}

struct Built {
    doc: Arc<Document>,
    name: Name,
    sample: Arc<ShutterSample>,
}

#[derive(PartialEq)]
struct Name {
    of: [Uuid; 2],
    times: [i64; 2],
    force: Option<MotionBlur>,
    clone: ((u32, u32), Option<On>, f32),
    pixels: u128,
}

#[cfg(test)]
pub(crate) mod testing {
    use std::cell::Cell;

    thread_local! {
        pub static APART: Cell<bool> = const { Cell::new(false) };
        pub static REUSED: Cell<usize> = const { Cell::new(0) };
    }
}

pub(super) struct Open(bool);

pub(super) fn open() -> Open {
    Open(BUILT.with_borrow_mut(|b| {
        let first = b.is_none();
        b.get_or_insert_with(Vec::new);
        first
    }))
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.0 {
            BUILT.take();
        }
    }
}

pub(super) struct Moment<'a> {
    pub doc: &'a Arc<Document>,
    pub comp: &'a Composition,
    pub layer: Uuid,
    pub times: (f64, f64),
    pub force: Option<MotionBlur>,
    pub clone: ((u32, u32), Option<On>, f32),
    pub pixels: &'a HashMap<Uuid, &'a CompLayerPixels>,
}

impl From<Sample> for ShutterSample {
    fn from((draws, camera): Sample) -> Self {
        Self {
            draws,
            camera,
            name: OnceLock::new(),
        }
    }
}

impl Moment<'_> {
    pub fn once(&self, build: impl FnOnce() -> Sample) -> Arc<ShutterSample> {
        let own = self.doc.comp(self.comp.id);
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut plain = !own.is_some_and(|c| std::ptr::eq(c, self.comp));
        #[cfg(test)]
        {
            plain |= testing::APART.get();
        }
        if plain {
            return Arc::new(build().into());
        }
        let step = |t: f64| (t * STEPS_A_SECOND).round() as i64;
        let name = Name {
            of: [self.comp.id, self.layer],
            times: [step(self.times.0), step(self.times.1)],
            force: self.force,
            clone: self.clone,
            pixels: decoded(self.pixels),
        };
        let again = BUILT.with_borrow(|b| {
            b.iter()
                .flatten()
                .find(|b| b.name == name && Arc::ptr_eq(&b.doc, self.doc))
                .map(|b| Arc::clone(&b.sample))
        });
        if let Some(sample) = again {
            #[cfg(test)]
            testing::REUSED.set(testing::REUSED.get() + 1);
            sample.name.get_or_init(|| Uuid::now_v7().as_u128());
            return sample;
        }
        let sample = Arc::new(ShutterSample::from(build()));
        BUILT.with_borrow_mut(|b| {
            if let Some(b) = b {
                b.push(Built {
                    doc: Arc::clone(self.doc),
                    name,
                    sample: Arc::clone(&sample),
                });
            }
        });
        sample
    }
}

fn decoded(pixels: &HashMap<Uuid, &CompLayerPixels>) -> u128 {
    let mut all: Vec<_> = pixels.values().collect();
    all.sort_unstable_by_key(|lp| lp.layer);
    let mut h = blake3::Hasher::new();
    for lp in all {
        feed(&mut h, lp);
    }
    let mut name = [0u8; 16];
    name.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(name)
}

fn feed(h: &mut blake3::Hasher, lp: &CompLayerPixels) {
    h.update(lp.layer.as_bytes());
    h.update(&lp.source_key.to_le_bytes());
    h.update(&lp.source_frame.to_le_bytes());
    let (to, by) = lp.blend.unwrap_or((i64::MIN, 0.0));
    h.update(&to.to_le_bytes());
    h.update(&by.to_bits().to_le_bytes());
    for size in [lp.width, lp.height, lp.elsewhere.len() as u32] {
        h.update(&size.to_le_bytes());
    }
    for other in &lp.elsewhere {
        h.update(&other.at.to_bits().to_le_bytes());
        feed(h, other);
    }
    h.update(&(lp.shutter.len() as u32).to_le_bytes());
    for (offset, moment) in &lp.shutter {
        h.update(&offset.to_bits().to_le_bytes());
        h.update(&[u8::from(moment.is_some())]);
        if let Some(moment) = moment {
            feed(h, moment);
        }
    }
}
