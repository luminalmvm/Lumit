use crate::{planes, roto, track};
use lumit_core::analysis::{Held, Points, View};
use lumit_core::model::{Document, ProjectItem};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Default)]
pub struct ExportAnalyses {
    pub(crate) planes: HashMap<Uuid, Arc<planes::PlaneRun>>,
    pub(crate) mattes: HashMap<Uuid, Arc<roto::RotoRun>>,
    pub(crate) cameras: HashMap<Uuid, Vec<Arc<track::Solved>>>,
    pub(crate) planar: HashMap<Uuid, Arc<track::PlanarSolved>>,
    points: Arc<Points>,
    on_disk: Option<fn(Uuid) -> bool>,
}

thread_local! {
    static CAPTURED: RefCell<Option<Arc<ExportAnalyses>>> = const { RefCell::new(None) };
}

pub(crate) static EXPORT: View<ExportAnalyses> = View(&CAPTURED);

impl ExportAnalyses {
    #[must_use]
    pub fn new(doc: &Document) -> Arc<Self> {
        let mut results = Self::default();
        let mut points = Points::default();
        for id in track::repair::repaired_ids(doc) {
            track::solves::capture(id, &mut results.cameras);
        }
        for item in &doc.items {
            match item {
                ProjectItem::Footage(f) => track::solves::capture(f.id, &mut results.cameras),
                ProjectItem::Composition(comp) => {
                    track::solves::capture(comp.id, &mut results.cameras);
                    for fx in comp.effects() {
                        let id = fx.id;
                        if let Some(run) = planes::analysed(id) {
                            results.planes.insert(id, run);
                        }
                        if let Some(run) = roto::propagated(id) {
                            results.mattes.insert(id, run);
                        }
                        if let Some(track) = track::planar(id) {
                            results.planar.insert(id, track);
                        }
                        points.capture(id);
                    }
                }
                _ => {}
            }
        }
        results.points = Arc::new(points);
        Arc::new(results)
    }

    #[must_use]
    pub fn on_disk(open: fn(Uuid) -> bool) -> Arc<Self> {
        Arc::new(Self {
            on_disk: Some(open),
            ..Self::default()
        })
    }

    pub(crate) fn read_back(self: Arc<Self>, doc: &Document) -> Arc<Self> {
        let Some(open) = self.on_disk else {
            return self;
        };
        if open(doc.id) {
            crate::sent::warm(doc);
            return Self::new(doc);
        }
        let mut read = Self::default();
        let mut points = Points::default();
        for job in planes::warm_jobs(doc) {
            read.planes
                .extend(planes::filed::read(&job).map(|run| (job.instance, run)));
        }
        for job in roto::warm_jobs(doc) {
            read.mattes
                .extend(roto::filed::read(&job).map(|run| (job.instance, run)));
        }
        for job in track::warm_jobs(doc) {
            track::read(&job, &mut read, &mut points);
        }
        read.points = Arc::new(points);
        Arc::new(read)
    }

    pub(crate) fn current(doc: &Document) -> Arc<Self> {
        CAPTURED
            .with_borrow(Clone::clone)
            .unwrap_or_else(|| Self::new(doc))
    }

    #[must_use]
    pub fn hold(self: &Arc<Self>) -> (Held<Self>, Held<Points>) {
        lumit_core::track::use_solve_store(&track::Store);
        (EXPORT.hold(self.clone()), self.points.hold())
    }

    pub fn with<R>(self: &Arc<Self>, read: impl FnOnce() -> R) -> R {
        let _held = self.hold();
        read()
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Weak;

#[derive(Default)]
pub(crate) struct Warming(HashMap<Uuid, Weak<AtomicBool>>);

pub(crate) fn settled(
    id: Uuid,
    flag: &AtomicBool,
    running: impl Fn() -> Option<(Uuid, Arc<AtomicBool>)>,
) -> bool {
    let stopping = || running().is_some_and(|(r, stop)| r == id && stop.load(Ordering::Relaxed));
    while !flag.load(Ordering::Relaxed) && stopping() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    !flag.load(Ordering::Relaxed)
}

impl Warming {
    pub(crate) fn register(&mut self, id: Uuid) -> Arc<AtomicBool> {
        let flag = self.0.get(&id).and_then(Weak::upgrade).unwrap_or_default();
        self.0.insert(id, Arc::downgrade(&flag));
        flag
    }

    pub(crate) fn forget(&mut self, closing: impl Fn(&Uuid) -> bool) {
        self.0.retain(|id, weak| {
            let Some(flag) = weak.upgrade() else {
                return false;
            };
            if closing(id) {
                flag.store(true, Ordering::Relaxed);
                return false;
            }
            true
        });
    }
}
