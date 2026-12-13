use super::HeadlessRenderer;
use lumit_core::comp_graph::GraphNode;
use lumit_core::fx::{effects::custom_shader, lfx, shader::ShaderProgram};
use lumit_core::model::{Document, EffectInstance, LayerKind, ProjectItem};
use lumit_eval::epoch::{Epoch, EpochToken};
use lumit_gpu::{engines::EffectEngines, GpuContext};
use std::collections::HashSet;
use std::io::Write;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};

type Request = (Arc<Document>, EpochToken);

pub(super) struct Preparation {
    wake: SyncSender<()>,
    pending: Arc<Mutex<Option<Request>>>,
    document: Weak<Document>,
    epoch: Epoch,
}

impl Preparation {
    fn new(gpu: GpuContext, effects: Arc<EffectEngines>) -> Option<Self> {
        let (wake, requests) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<Request>));
        let next = Arc::clone(&pending);
        std::thread::Builder::new()
            .name("lumit-project-pipelines".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    let Some((doc, epoch)) =
                        next.lock().ok().and_then(|mut pending| pending.take())
                    else {
                        continue;
                    };
                    prepare(&gpu, &effects, &doc, &epoch);
                }
            })
            .ok()?;
        Some(Self {
            wake,
            pending,
            document: Weak::new(),
            epoch: Epoch::new(),
        })
    }

    fn submit(&mut self, doc: &Arc<Document>) {
        if self.document.as_ptr() == Arc::as_ptr(doc) {
            return;
        }
        if let Ok(mut pending) = self.pending.lock() {
            self.document = Arc::downgrade(doc);
            self.epoch.bump();
            *pending = Some((Arc::clone(doc), self.epoch.token()));
            let _ = self.wake.try_send(());
        }
    }
}

impl Drop for Preparation {
    fn drop(&mut self) {
        self.epoch.bump();
    }
}

fn effects(doc: &Document) -> impl Iterator<Item = &EffectInstance> {
    doc.items
        .iter()
        .filter_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp),
            _ => None,
        })
        .flat_map(|comp| {
            let layers = comp.layers.iter().flat_map(|layer| {
                let clips = match &layer.kind {
                    LayerKind::Sequence { clips } => clips.as_slice(),
                    _ => &[],
                };
                layer
                    .effects
                    .iter()
                    .chain(layer.graph.nodes.iter())
                    .chain(clips.iter().flat_map(|clip| &clip.effects))
            });
            layers.chain(comp.graph.iter().flat_map(|graph| {
                graph.nodes.iter().filter_map(|node| match node {
                    GraphNode::Fx(effect) => Some(effect),
                    _ => None,
                })
            }))
        })
}

fn shader(effect: &EffectInstance) -> Option<(&'static ShaderProgram, bool)> {
    let name = effect.effect.match_name.as_str();
    if name == "custom_shader" {
        return custom_shader::program_of(effect).map(|program| (program, false));
    }
    let installed = lfx::installed(name)?;
    if installed.built.is_off() {
        return None;
    }
    let program = installed.built.program.as_ref().ok()?;
    Some((*program, true))
}

fn prepare(gpu: &GpuContext, engines: &EffectEngines, doc: &Document, epoch: &EpochToken) {
    let mut seen = HashSet::new();
    let ready = || lumit_gpu::pipeline_cache::background_ready(gpu, || epoch.cancelled());
    gpu.set_working_bits(doc.colour_depth.bits());
    for effect in effects(doc) {
        if epoch.cancelled() || gpu.device_lost() {
            return;
        }
        let Some((program, lfx)) = shader(effect) else {
            continue;
        };
        if !seen.insert((program.source_hash, lfx)) {
            continue;
        }
        if !ready() {
            return;
        }
        let engine = engines.for_gpu(gpu);
        if lfx {
            for (key, text) in &program.passes {
                if !ready() {
                    return;
                }
                let _ = engine.lfx_pipeline(gpu, *key, text);
            }
        } else {
            let _ = engine.prepare_shader(gpu, program.source_hash, &program.assembled);
        }
    }
    if std::env::var_os("LUMIT_PIPELINE_TRACE").is_some() {
        let _ = writeln!(
            std::io::stderr(),
            "lumit-render: project shader preparation visited {} programs",
            seen.len()
        );
    }
}

impl HeadlessRenderer {
    pub fn prepare_project_pipelines(&mut self, doc: &Arc<Document>) {
        let Some(parts) = &self.parts else { return };
        if self.pipeline_preparation.is_none() {
            self.pipeline_preparation =
                Preparation::new(self.gpu.clone_handle(), Arc::clone(&parts.fx));
        }
        if let Some(preparation) = &mut self.pipeline_preparation {
            preparation.submit(doc);
        }
    }
}
