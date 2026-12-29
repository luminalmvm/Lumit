//! What a walk through a comp's layers carries down into the comps it
//! walks into.

use lumit_core::group::retime::On;

pub(super) type Copied = ((u32, u32), Option<On>, f32, u8);

/// What a walk carries beyond the frame, handed on to every comp it walks
/// into.
#[derive(Clone, Copy)]
pub(super) struct Walk<'a> {
    /// Which copy of how many this walk's layers are rendered as, for their
    /// Clone index drivers. It goes down into every precomp and node graph
    /// the walk reaches, so a Clone index anywhere in a clone picture reads
    /// that picture's number.
    pub(super) clone: (u32, u32),
    /// A placed node graph's own Input values, when the comp being walked is
    /// that graph (docs/impl/node-graph-comp.md §5.3). Empty on every other
    /// walk, which is a graph on its own defaults.
    pub(super) values: &'a [(String, lumit_core::model::EffectValue)],
    pub(super) quiet: &'a [(String, lumit_core::model::EffectValue)],
    /// This walk is a comp built again at another moment, for a temporal
    /// effect further up to read as its neighbour. A neighbour carries no
    /// neighbours of its own, so nothing in it builds any: otherwise an Echo
    /// over a Precomp that holds an Echo builds the whole of the inside once
    /// for every frame of both windows, only to throw it away.
    pub(super) rebuild: bool,
    pub(super) apart: bool,
    pub(super) sampled: bool,
    pub(super) shifted: bool,
    /// How a collapsed precomp's layers are seen: through the camera of the
    /// comp it was collapsed into, in that comp's frame, inside the collapsed
    /// layers' placement. `None` is this comp's own.
    pub(super) seen_through: Option<super::raster_scale::Seen>,
    pub(super) magnified: f32,
    pub(super) video: Option<&'a Sources>,
    pub(super) chain: Option<&'a [(f32, f32)]>,
    pub(super) through: Option<&'a super::motion_blur::Through<'a>>,
    pub(super) on: Option<On>,
    pub(super) shadow_sides: Option<[u32; 2]>,
    pub(super) host: Option<super::room::Host>,
    pub(super) strips: u8,
}

impl Walk<'_> {
    pub(super) fn copied(&self) -> Copied {
        (self.clone, self.on, self.magnified, self.strips)
    }
}

impl Walk<'static> {
    /// An ordinary walk: the first copy of one, and no values handed in.
    pub(super) const PLAIN: Walk<'static> = Walk {
        clone: lumit_core::fx::drivers::NO_CLONE,
        values: &[],
        quiet: &[],
        rebuild: false,
        apart: false,
        sampled: false,
        shifted: false,
        seen_through: None,
        magnified: 1.0,
        video: None,
        chain: None,
        through: None,
        on: None,
        shadow_sides: None,
        host: None,
        strips: 0,
    };
}

type Values = Vec<(String, lumit_core::model::EffectValue)>;

#[derive(Default)]
pub(super) struct Handed {
    pub(super) values: Values,
    pub(super) quiet: Values,
}

impl Handed {
    pub(super) fn of(
        doc: &std::sync::Arc<lumit_core::model::Document>,
        (comp, layer): (&lumit_core::model::Composition, &lumit_core::model::Layer),
        inst: &lumit_core::model::EffectInstance,
        graph: &lumit_core::comp_graph::CompGraph,
        times: (f64, f64),
        drivers: Option<&lumit_core::fx::drivers::ResolvedDrivers>,
    ) -> Self {
        use lumit_core::comp_graph::{demands, time};
        let values = lumit_core::fx::effects::node_graph::overrides_of(inst, graph, drivers);
        let quiet = if time::reads_other_times(doc, graph) {
            demands::host_values(doc.into(), (comp, Some(layer)), inst, graph, times)
        } else {
            Vec::new()
        };
        Self { values, quiet }
    }
}

impl super::motion_blur::Through<'_> {
    pub(super) fn splice(
        &self,
        doc: &std::sync::Arc<lumit_core::model::Document>,
        spliced_in: &mut [crate::draw::CompLayerDraw],
    ) {
        let (comp, layer, context, t_comp, parent) =
            (self.comp, self.layer, self.context, self.t, self.parent);
        let lights = super::shading::seen_lights(comp, t_comp, context);
        for d in spliced_in {
            if d.three_d {
                super::shading::add_lights(d, &lights);
            }
            if layer.switches.three_d && !d.three_d {
                d.three_d = true;
                d.ends_run = true;
                d.z = 0.0;
                d.rotation_x_deg = 0.0;
                d.rotation_y_deg = 0.0;
            }
            crate::realise::scene::collapsed(d, doc, comp, layer, parent, t_comp);
            if let crate::draw::DrawSource::Model(m) = &mut d.source {
                super::film_path::carried(m, parent);
            }
            d.pre = Some(match d.pre {
                Some(p) => lumit_gpu::composite::concat_place(parent, p),
                None => parent,
            });
            d.temporal_below = None;
            if matches!(d.source, crate::draw::DrawSource::Adjust) {
                d.accumulation_below = None;
                d.flow_below = Vec::new();
            }
        }
    }
}

pub(super) fn deeper(
    chain: &[(f32, f32)],
    scale: f32,
    comp: &lumit_core::model::Composition,
) -> Vec<(f32, f32)> {
    let most = super::raster_scale::most(comp.width, comp.height) as f32;
    chain.iter().copied().chain([(scale, most)]).collect()
}

pub(crate) type Sources = std::collections::HashMap<uuid::Uuid, (wgpu::Texture, u128, (u32, u32))>;

pub(crate) fn with_video(
    doc: &std::sync::Arc<lumit_core::model::Document>,
    comp: &lumit_core::model::Composition,
    t: f64,
    pixels: &std::collections::HashMap<uuid::Uuid, &crate::decode::CompLayerPixels>,
    visited: &mut Vec<uuid::Uuid>,
    keys: &dyn crate::cache::NestedKeyer,
    sources: Option<&Sources>,
) -> Vec<crate::draw::CompLayerDraw> {
    super::comp_walk(
        doc,
        comp,
        t,
        t,
        pixels,
        visited,
        Some(keys),
        false,
        Walk {
            video: sources,
            chain: Some(&[]),
            ..Walk::PLAIN
        },
        None,
    )
}
