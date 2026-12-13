use crate::draw::{CompLayerDraw, DrawSource};
use lumit_core::model::Document;
use lumit_core::time::CompTime;
use lumit_eval::epoch::{Epoch, EpochToken};
use lumit_gpu::{mesh::MeshPreparation, GpuContext};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Weak};
use uuid::Uuid;

pub(super) struct ModelPreparation {
    pub gpu: GpuContext,
    pub preparation: MeshPreparation,
    pub scale: f32,
    pub samples: u32,
}

struct Job {
    document: Arc<Document>,
    comp: Uuid,
    time: CompTime,
    epoch: EpochToken,
    models: Option<ModelPreparation>,
}

pub(super) struct GraphicsAhead {
    jobs: SyncSender<Job>,
    document: Weak<Document>,
    recent: VecDeque<(Uuid, CompTime)>,
    epoch: Epoch,
}

impl GraphicsAhead {
    pub(super) fn start() -> Option<Self> {
        let (jobs, queue) = mpsc::sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("lumit-graphics-ahead".into())
            .spawn(move || {
                while let Ok(job) = queue.recv() {
                    if job.epoch.cancelled() {
                        continue;
                    }
                    let Some(comp) = job.document.comp(job.comp) else {
                        continue;
                    };
                    let _stop = crate::cancel::Scope::new(job.epoch);
                    let time = job.time.0.to_f64();
                    let draws = crate::build::build_comp_draws_at(
                        &job.document,
                        comp,
                        time,
                        time,
                        &HashMap::new(),
                        &mut vec![job.comp],
                        None,
                        false,
                    );
                    if let Some(models) = &job.models {
                        prepare_models(&draws, &models.gpu, &models.preparation);
                        if !crate::cancel::requested()
                            && draws
                                .iter()
                                .any(|draw| matches!(draw.source, DrawSource::Model(_)))
                        {
                            let size = lumit_gpu::composite::scaled_size(
                                comp.width,
                                comp.height,
                                models.scale,
                            );
                            models
                                .preparation
                                .warm_targets(&models.gpu, size, models.samples);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs,
            document: Weak::new(),
            recent: VecDeque::new(),
            epoch: Epoch::new(),
        })
    }

    pub(super) fn prepare(
        &mut self,
        doc: &Arc<Document>,
        comp: Uuid,
        time: CompTime,
        models: Option<ModelPreparation>,
    ) {
        if self.document.as_ptr() != Arc::as_ptr(doc) {
            self.epoch.bump();
            self.document = Arc::downgrade(doc);
            self.recent.clear();
        }
        if self.recent.contains(&(comp, time)) {
            return;
        }
        let job = Job {
            document: Arc::clone(doc),
            comp,
            time,
            epoch: self.epoch.token(),
            models,
        };
        if self.jobs.try_send(job).is_ok() {
            self.recent.push_front((comp, time));
            self.recent.truncate(32);
        }
    }
}

fn prepare_models(draws: &[CompLayerDraw], gpu: &GpuContext, preparation: &MeshPreparation) {
    for draw in draws {
        if crate::cancel::requested() {
            return;
        }
        match &draw.source {
            DrawSource::Model(model) => {
                let shadows = draw.lights.iter().any(|light| light.shadow_darkness > 0.0);
                preparation.prepare(gpu, &model.scene, shadows);
            }
            DrawSource::Nested { draws, .. } => prepare_models(draws, gpu, preparation),
            _ => {}
        }
    }
}

impl Drop for GraphicsAhead {
    fn drop(&mut self) {
        self.epoch.bump();
    }
}
