use super::HeadlessRenderer;
use lumit_core::comp_graph::GraphNode;
use lumit_core::fx::{effects::custom_shader, lfx, shader::ShaderProgram};
use lumit_core::model::{Document, EffectInstance, LayerKind, ProjectItem};
use lumit_core::sequence::list::Revision;
use lumit_eval::epoch::{Epoch, EpochToken};
use lumit_gpu::{engines::EffectEngines, GpuContext};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, Weak};
use uuid::Uuid;

type Request = (Arc<Document>, EpochToken);

pub(super) struct Preparation {
    wake: SyncSender<()>,
    pending: Arc<Mutex<Option<Request>>>,
    document: Weak<Document>,
    epoch: Epoch,
    extensions: u64,
}

impl Preparation {
    fn new(gpu: GpuContext, effects: Arc<EffectEngines>) -> Option<Self> {
        let (wake, requests) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<Request>));
        let next = Arc::clone(&pending);
        std::thread::Builder::new()
            .name("lumit-project-pipelines".into())
            .spawn(move || {
                let mut discovery = Discovery::default();
                while requests.recv().is_ok() {
                    let Some((doc, epoch)) =
                        next.lock().ok().and_then(|mut pending| pending.take())
                    else {
                        continue;
                    };
                    discovery.prepare(&gpu, &effects, &doc, &epoch);
                }
            })
            .ok()?;
        Some(Self {
            wake,
            pending,
            document: Weak::new(),
            epoch: Epoch::new(),
            extensions: 0,
        })
    }

    fn submit(&mut self, doc: &Arc<Document>) {
        let extensions = lfx::revision();
        if self.document.as_ptr() == Arc::as_ptr(doc) && self.extensions == extensions {
            return;
        }
        if let Ok(mut pending) = self.pending.lock() {
            self.document = Arc::downgrade(doc);
            self.extensions = extensions;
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

type Program = (&'static ShaderProgram, bool);

#[derive(Default)]
struct Discovery {
    clips: HashMap<(Uuid, Uuid), (Revision, Vec<Program>)>,
    extensions: u64,
    prepared: HashSet<(u64, bool)>,
    bits: u32,
}

impl Discovery {
    fn programs(&mut self, doc: &Document, epoch: &EpochToken) -> Option<Vec<Program>> {
        let extensions = lfx::revision();
        if self.extensions != extensions {
            self.extensions = extensions;
            self.clips.clear();
        }
        let mut programs = Vec::new();
        let mut keep = HashSet::new();
        for item in &doc.items {
            let ProjectItem::Composition(comp) = item else {
                continue;
            };
            for layer in &comp.layers {
                if epoch.cancelled() {
                    return None;
                }
                programs.extend(
                    layer
                        .effects
                        .iter()
                        .chain(&layer.graph.nodes)
                        .filter_map(shader),
                );
                let LayerKind::Sequence { clips } = &layer.kind else {
                    continue;
                };
                if layer.audio_only || clips.is_empty() {
                    continue;
                }
                let key = (comp.id, layer.id);
                keep.insert(key);
                if let Some((revision, known)) = self.clips.get(&key) {
                    if clips.unchanged(revision) {
                        programs.extend_from_slice(known);
                        continue;
                    }
                }
                let mut unique = HashSet::new();
                let mut found = Vec::new();
                for clip in clips {
                    if epoch.cancelled() {
                        return None;
                    }
                    for (program, lfx) in clip.effects.iter().filter_map(shader) {
                        if unique.insert((program.source_hash, lfx)) {
                            found.push((program, lfx));
                        }
                    }
                }
                programs.extend_from_slice(&found);
                self.clips.insert(key, (clips.revision(), found));
            }
            if let Some(graph) = &comp.graph {
                programs.extend(graph.nodes.iter().filter_map(|node| match node {
                    GraphNode::Fx(effect) => shader(effect),
                    _ => None,
                }));
            }
        }
        for group in &doc.grade_groups {
            programs.extend(group.pre.iter().chain(&group.post).filter_map(shader));
        }
        self.clips.retain(|key, _| keep.contains(key));
        Some(programs)
    }
}

fn shader(effect: &EffectInstance) -> Option<(&'static ShaderProgram, bool)> {
    let name = effect.effect.match_name.as_str();
    if name == "custom_shader" {
        return custom_shader::program_of(effect).map(|program| (program, false));
    }
    lfx::extension_of(name)?;
    let installed = lfx::installed(name)?;
    if installed.built.is_off() {
        return None;
    }
    let program = installed.built.program.as_ref().ok()?;
    Some((*program, true))
}

impl Discovery {
    fn prepare(
        &mut self,
        gpu: &GpuContext,
        engines: &EffectEngines,
        doc: &Document,
        epoch: &EpochToken,
    ) {
        let Some(mut programs) = self.programs(doc, epoch) else {
            return;
        };
        let bits = doc.colour_depth.bits();
        let mut seen = HashSet::new();
        programs.retain(|(program, extension)| seen.insert((program.source_hash, *extension)));
        if self.bits == bits && self.prepared == seen {
            return;
        }
        let ready = || lumit_gpu::pipeline_cache::background_ready(gpu, || epoch.cancelled());
        gpu.set_working_bits(bits);
        self.prepared.clear();
        self.bits = bits;
        for (program, extension) in programs {
            if epoch.cancelled() || gpu.device_lost() || !ready() {
                return;
            }
            let engine = engines.for_gpu(gpu);
            if extension {
                for (i, (_, text)) in program.passes.iter().enumerate() {
                    if !ready() {
                        return;
                    }
                    let _ = engine.lfx_pipeline(gpu, text, i + 1 == program.passes.len());
                }
            } else {
                let _ = engine.prepare_shader(gpu, &program.assembled);
            }
        }
        if std::env::var_os("LUMIT_PIPELINE_TRACE").is_some() {
            let _ = writeln!(
                std::io::stderr(),
                "lumit-render: project shader preparation visited {} programs",
                seen.len()
            );
        }
        self.prepared = seen;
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
