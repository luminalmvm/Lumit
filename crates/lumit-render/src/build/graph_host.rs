use lumit_core::comp_graph::time::{reads_other_times, At, Clock};
use lumit_core::comp_graph::{GraphView, InputKind};
use lumit_core::model::{Composition, Document, EffectInstance, Layer};

use super::*;

pub(super) const MAX_REPEAT_STEPS: usize = 4096;
pub(super) const MAX_TIMED_STEPS: usize = 1 << 15;

pub(super) type Landed = (Uuid, std::borrow::Cow<'static, str>, Option<usize>);

#[derive(Clone, Copy)]
pub(super) struct GraphLower<'a> {
    pub(super) doc: &'a Arc<lumit_core::model::Document>,
    pub(super) t: f64,
    pub(super) frame_t: f64,
    pub(super) pixels_by_layer: &'a PixelsByLayer<'a>,
    pub(super) keys: Option<&'a dyn crate::cache::NestedKeyer>,
    pub(super) audio: &'a crate::audio_tap::DocumentAudio<'a>,
    pub(super) pixels_for: &'a dyn Fn(&lumit_core::model::Layer) -> Option<LayerPixels>,
    pub(super) clone: (u32, u32),
    pub(super) sampled: bool,
    pub(super) magnified: f32,
    pub(super) host: Option<&'a lumit_core::model::Layer>,
    pub(super) fps: Option<f64>,
    pub(super) at: At,
    pub(super) raw: &'a PixelsByLayer<'a>,
    pub(super) boxes: &'a [(Uuid, f64)],
    pub(super) clock: Clock,
    pub(super) heard: (&'a Composition, f64),
}

pub(super) fn graph_comp_draw(
    lower: &GraphLower<'_>,
    comp: &lumit_core::model::Composition,
    graph: &lumit_core::comp_graph::CompGraph,
    view: lumit_core::comp_graph::GraphView<'_>,
    visited: &[Uuid],
) -> CompLayerDraw {
    let audio = crate::audio_tap::DocumentAudio::new(lower.doc, comp, lower.t);
    let timed = reads_other_times(lower.doc, graph);
    let mut boxes = Vec::new();
    if timed {
        graph_boxes::comp_boxes(lower.doc, comp, &mut Vec::new(), &mut boxes);
    }
    let lower = GraphLower {
        audio: &audio,
        host: None,
        fps: None,
        boxes: &boxes,
        clock: Clock::of(comp),
        heard: (comp, 0.0),
        ..*lower
    };
    let mut plan = empty(comp, lower.doc);
    let scope = Scope::new((comp, graph), view, None, visited.to_vec(), timed);
    plan.output = match timed {
        true => lower.with_at(lower.at, |lower| lower.lower(&scope, &mut plan)),
        false => lower.lower(&scope, &mut plan),
    };
    let (w, h) = (comp.width as f32, comp.height as f32);
    CompLayerDraw {
        layer: comp.id,
        source: DrawSource::Graph(Box::new(plan)),
        natural_size: (w, h),
        position: (w * 0.5, h * 0.5),
        anchor: (w * 0.5, h * 0.5),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        ends_run: false,
        matte: None,
        display_blend: false,
        blend: lumit_gpu::composite::Blend::Normal,
        mask_cov: None,
        pre: None,
        fx: Default::default(),
        fx_ids: Vec::new(),
        neighbours: Vec::new(),
        flow_fields: Vec::new(),
        colour_tables: Vec::new(),
        dof_inputs: Vec::new(),
        mattes: Vec::new(),
        mask_paths: Vec::new(),
        roto_mattes: Vec::new(),
        planes: Vec::new(),
        points_schedules: Vec::new(),
        flare_lens_files: Vec::new(),
        graph_fx: Vec::new(),
        fx_ref_width: Some(comp.width as f32),
        fx_input_key: None,
        mb: Vec::new(),
        lights: Vec::new(),
        material: Default::default(),
        temporal_below: None,
        accumulation_below: None,
        flow_below: Vec::new(),
        before: None,
        in_scene: None,
        reads: crate::same_read::whole(lower.doc, comp.id),
    }
}

fn empty(comp: &Composition, doc: &Document) -> GraphDraw {
    GraphDraw {
        width: comp.width,
        height: comp.height,
        room: doc.graph_room.frames(),
        steps: Vec::new(),
        output: None,
        elsewhen: Vec::new(),
    }
}

pub(super) struct Host<'a> {
    pub(super) doc: &'a Arc<Document>,
    pub(super) comp: &'a Composition,
    pub(super) layer: Uuid,
    pub(super) t: (f64, f64),
    pub(super) frame_pixels: &'a HashMap<Uuid, &'a CompLayerPixels>,
    pub(super) from: (&'a [Uuid], Option<&'a dyn crate::cache::NestedKeyer>),
    pub(super) by: moments::For,
}

impl Host<'_> {
    fn on(&self) -> Option<On> {
        let frame = self.by.on.map_or(self.t.1, |on| on.frame);
        GroupClocks::new(self.comp).on(self.layer, frame)
    }

    pub(super) fn moment(&self, at: &At) -> Option<Moment> {
        let layer = self.comp.layers.iter().find(|l| l.id == self.layer)?;
        let time = at.t + layer.start_offset.0.to_f64();
        let on = self.on();
        Some(Moment { time, on })
    }

    pub(super) fn picture(&self, e: &EffectInstance, row: Option<&str>, at: &At) -> LayerInputDraw {
        let Some(moment) = self.moment(at) else {
            return LayerInputDraw::Absent;
        };
        let forced = at
            .forced
            .map(|mb| forced(self.doc, self.comp, self.layer, mb));
        let (doc, comp) = forced
            .as_ref()
            .map_or((self.doc, self.comp), |(doc, comp)| (doc, comp));
        let by = moments::For {
            rebuild: true,
            sampled: self.by.sampled || at.sample,
            ..self.by
        };
        let times = (moment, self.t.1);
        let found = match row {
            Some(row) => {
                moments::picture_at(doc, comp, times, self.frame_pixels, self.from, by, (e, row))
            }
            None => {
                let who = (self.layer, e.id, !at.bounded);
                moments::own_picture_at(doc, comp, times, self.frame_pixels, self.from, by, who)
                    .map(|(d, _)| d)
            }
        };
        found.map_or(LayerInputDraw::Absent, LayerInputDraw::Layer)
    }
}

fn forced(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: Uuid,
    mb: MotionBlur,
) -> (Arc<Document>, Composition) {
    let force = |comp: &Composition| lumit_core::fx::temporal::motion_blur_forced(comp, mb);
    let host = comp.layers.iter().find(|l| l.id == layer);
    let nested = host.and_then(|l| match l.kind {
        lumit_core::model::LayerKind::Precomp { comp } => Some(comp),
        _ => None,
    });
    let below = if host.is_some_and(Layer::is_adjustment) {
        force(comp)
    } else {
        comp.clone()
    };
    let Some(nested) = nested else {
        return (Arc::clone(doc), below);
    };
    let mut changed = Document::clone(doc);
    for item in &mut changed.items {
        if let lumit_core::model::ProjectItem::Composition(c) = item {
            if c.id == nested {
                *c = Arc::new(force(c));
            }
        }
    }
    (Arc::new(changed), below)
}

pub(super) fn fill(
    plan: &mut GraphDraw,
    fresh: bool,
    mut picture: impl FnMut(usize, &At) -> Option<LayerInputDraw>,
) {
    for want in std::mem::take(&mut plan.elsewhen) {
        let Some(input) = picture(want.nth, &want.at) else {
            plan.elsewhen.push(want);
            continue;
        };
        let absent = matches!(input, LayerInputDraw::Absent);
        if let Some(step) = plan.steps.get_mut(want.step) {
            *step = match absent && fresh && !want.at.still() && want.nth == 0 {
                true => GraphStep::Provided,
                false => GraphStep::Picture(input),
            };
        }
    }
}

pub(super) struct Applied<'a> {
    pub(super) drivers: Option<&'a lumit_core::fx::drivers::ResolvedDrivers>,
    pub(super) owner: Option<&'a Layer>,
    pub(super) asks: Option<Uuid>,
    pub(super) wrapped: bool,
    pub(super) by: moments::For,
    pub(super) comp: &'a Composition,
    pub(super) t: (f64, f64),
    pub(super) path: &'a [Uuid],
    pub(super) keys: Option<&'a dyn crate::cache::NestedKeyer>,
}

impl Applied<'_> {
    pub(super) fn draw(
        &self,
        lower: &GraphLower<'_>,
        e: &EffectInstance,
        feed: &dyn Fn(&EffectInstance, &str) -> Option<DofInputDraw>,
    ) -> GraphDraw {
        let doc = lower.doc;
        let mut path = self.path.to_vec();
        let inner = lumit_core::fx::effects::node_graph::comp_of(e)
            .filter(|id| !lumit_core::nesting::stops(&path, id))
            .and_then(|id| doc.comp(id))
            .and_then(|c| c.graph.as_ref().map(|g| (c, g)));
        let Some((inner_comp, graph)) = inner else {
            return empty(self.comp, doc);
        };
        path.push(inner_comp.id);
        let mut plan = empty(inner_comp, doc);
        let timed = reads_other_times(doc, graph);
        let mut boxes = Vec::new();
        if timed {
            graph_boxes::comp_boxes(doc, inner_comp, &mut Vec::new(), &mut boxes);
        }
        let root = At::new(lower.t, lower.frame_t).sampled(lower.sampled);
        let lower = GraphLower {
            at: root,
            boxes: &boxes,
            clock: match self.owner {
                Some(layer) => Clock::on(self.comp, layer),
                None => Clock::of(self.comp),
            },
            heard: (self.comp, self.t.0 - lower.t),
            ..*lower
        };
        let overrides = lumit_core::fx::effects::node_graph::overrides_of(e, graph, self.drivers);
        let quiet = if timed {
            let docs = lumit_core::comp_graph::demands::Docs::from(doc);
            let host = (self.comp, self.owner);
            let times = (self.t.0, lower.t);
            lumit_core::comp_graph::demands::host_values(docs, host, e, graph, times)
        } else {
            Vec::new()
        };
        let rows: Vec<&str> = graph
            .inputs()
            .filter(|i| i.kind == InputKind::Picture)
            .map(|i| i.id.as_str())
            .collect();
        let fed = |lower: &GraphLower<'_>, nth: usize, plan: &mut GraphDraw| {
            let here = lower.at == root;
            plan.steps.push(match nth {
                0 if here => GraphStep::Provided,
                nth => GraphStep::Picture(
                    rows.get(nth)
                        .filter(|_| here)
                        .and_then(|row| feed(e, row))
                        .map_or(LayerInputDraw::Absent, LayerInputDraw::Layer),
                ),
            });
            let step = plan.steps.len() - 1;
            if !here {
                plan.elsewhen.push(crate::graph_draw::Elsewhen {
                    step,
                    nth,
                    at: lower.at,
                });
            }
            Some(step)
        };
        let view = GraphView {
            values: &overrides,
            quiet: &quiet,
            pictures_fed: true,
        };
        let scope = Scope::new((inner_comp, graph), view, Some(&fed), path, timed);
        plan.output = match timed {
            true => lower.with_at(root, |lower| lower.lower(&scope, &mut plan)),
            false => lower.lower(&scope, &mut plan),
        };
        let host = self.asks.map(|layer| Host {
            doc,
            comp: self.comp,
            layer,
            t: self.t,
            frame_pixels: lower.raw,
            from: (self.path, self.keys),
            by: self.by,
        });
        fill(&mut plan, true, |nth, at| match (&host, nth) {
            (Some(_), 0) if self.wrapped => None,
            (Some(host), 0) => Some(host.picture(e, None, at)),
            (Some(host), nth) => Some(host.picture(e, rows.get(nth).copied(), at)),
            (None, _) => Some(LayerInputDraw::Absent),
        });
        plan
    }
}
