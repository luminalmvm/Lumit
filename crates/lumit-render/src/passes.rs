use crate::gpufx::{AuxSlot, GpuEffect};
use lumit_core::fx::effects::scene_pass::{
    parts_of as parts_of_text, PartMatte, PassKind, ScenePass, SceneRead,
};
use lumit_core::fx::{params::Params, registry::EffectMetadata};
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, ProjectItem,
};
use lumit_core::ops::Op;
use lumit_core::planes::sources::{each_stack_mut, worn};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

pub(crate) fn depth_read() -> Option<SceneRead> {
    Some(SceneRead {
        pass: PassKind::Depth,
        from_camera: false,
        parts: Vec::new(),
    })
}

pub(crate) struct ScenePassFx;
impl GpuEffect for ScenePassFx {
    fn match_name(&self) -> &'static str {
        <ScenePass as EffectMetadata>::SCHEMA.match_name
    }

    fn run(
        &self,
        _fx: &FxEngine,
        _ctx: &GpuContext,
        tex: &wgpu::Texture,
        _w: u32,
        _h: u32,
        _p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        aux.layer_input().unwrap_or(tex).clone()
    }
}

pub(crate) struct PartMatteFx;
impl GpuEffect for PartMatteFx {
    fn match_name(&self) -> &'static str {
        <PartMatte as EffectMetadata>::SCHEMA.match_name
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let part = PartMatte::read(p);
        fx.set_matte(
            ctx,
            tex,
            w,
            h,
            aux.layer_input(),
            &lumit_gpu::fx::utility::SetMatteOp {
                channel: 0,
                combine: true,
                invert: part.invert,
                mix: (part.mix / 100.0).clamp(0.0, 1.0),
            },
        )
    }
}

pub(crate) fn is_3d_precomp(doc: &Document, l: &Layer) -> bool {
    match l.kind {
        LayerKind::Precomp { comp } => doc
            .comp(comp)
            .is_some_and(|c| c.layers.iter().any(|l| l.switches.three_d)),
        _ => false,
    }
}

/// The parts of a Model layer, or of the 3D layers in the comp a Precomp layer
/// holds, top layer first: each one's number and the name to show. `None` for
/// any other layer. A model that hasn't been read yet is read now.
#[must_use]
pub fn scene_parts(doc: &Document, l: &Layer) -> Option<Vec<(u32, String)>> {
    let mut parts = Vec::new();
    match l.kind {
        LayerKind::Model { .. } => parts_of(doc, l, &mut parts),
        LayerKind::Precomp { comp } if is_3d_precomp(doc, l) => doc
            .comp(comp)?
            .layers
            .iter()
            .filter(|l| l.switches.three_d)
            .for_each(|inner| parts_of(doc, inner, &mut parts)),
        _ => return None,
    }
    Some(parts)
}

fn parts_of(doc: &Document, l: &Layer, parts: &mut Vec<(u32, String)>) {
    let id = l.id.as_bytes();
    match &l.kind {
        LayerKind::Model { item, .. } => {
            let Some(scene) = crate::model::scene(doc, *item) else {
                return;
            };
            parts.extend(scene.parts(id, &l.name));
        }
        LayerKind::Camera { .. } | LayerKind::Light { .. } => {}
        _ => parts.push((lumit_scene::parts::layer_number(id), l.name.clone())),
    }
}

/// Fresh ids for comps about to be added as copies, with each Part matte's
/// parts going by their new numbers, as a part's number comes from its layer's
/// id. A pick of a layer outside the copies keeps its number.
pub fn fresh_ids_keeping_parts(
    doc: &Document,
    comps: &mut [Composition],
) -> Option<lumit_core::edits::identity::Remap> {
    let picks = |c: &Composition| {
        c.effects()
            .any(|e| e.effect.match_name == "part_matte" && e.text("parts").is_some())
    };
    let before = comps
        .iter()
        .any(picks)
        .then(|| comps.iter().map(|c| c.layers.clone()).collect::<Vec<_>>());
    let models: Vec<_> = comps
        .iter()
        .flat_map(|c| &c.layers)
        .filter_map(|layer| match layer.kind {
            LayerKind::Model { item, .. } => Some((item, layer.id)),
            _ => None,
        })
        .collect();
    let mut remap = lumit_core::edits::fresh_ids(comps);
    for (item, owner) in models {
        let copy = *remap.get(&owner)?;
        crate::model_material::copied_addresses(doc, item, owner, copy, &mut remap);
    }
    let Some(before) = before else {
        return Some(remap);
    };
    let pairs = before
        .iter()
        .flatten()
        .zip(comps.iter().flat_map(|c| &c.layers));
    let numbers = numbers_between(doc, pairs);
    for e in comps.iter_mut().flat_map(Composition::effects_mut) {
        renumber(e, &numbers);
    }
    Some(remap)
}

/// A Scene pass or Part matte on `copy` whose Source names `old`, the layer it
/// was copied from, names the copy instead, with its picks going by the copy's
/// numbers. A row naming any other layer rightly keeps naming it.
pub fn follow_copy(doc: &Document, old: &Layer, copy: &mut Layer) {
    follow_copies(doc, std::slice::from_ref(old), std::slice::from_mut(copy));
}

pub fn follow_copies(doc: &Document, old: &[Layer], copies: &mut [Layer]) {
    let ids: Vec<_> = old
        .iter()
        .zip(&*copies)
        .map(|(o, c)| (o.id, c.id))
        .collect();
    let followed = |e: &EffectInstance| {
        let source = matches!(e.effect.match_name.as_str(), "scene_pass" | "part_matte")
            .then(|| e.layer_ref("source"))??;
        ids.iter()
            .find(|(old, new)| source == *old || source == *new)
            .map(|(_, new)| *new)
    };
    let mut copied = copies.iter();
    if !copied.any(|c| worn(c).any(|e| followed(e).is_some())) {
        return;
    }
    let numbers = numbers_between(doc, old.iter().zip(&*copies));
    let mut follow = |stack: &mut Vec<EffectInstance>| {
        for e in stack {
            let Some(id) = followed(e) else {
                continue;
            };
            renumber(e, &numbers);
            for p in e.params.iter_mut().filter(|p| p.id == "source") {
                p.value = EffectValue::Layer(Some(id));
            }
        }
    };
    for copy in copies.iter_mut() {
        each_stack_mut(copy, &mut follow);
    }
}

pub fn follow_link_copies(doc: &Document, comp: &Composition, ops: &mut [Op]) {
    let mut effects = comp.layers.iter().flat_map(worn);
    if !effects.any(|e| e.effect.match_name == "part_matte") {
        return;
    }
    let mut made = Vec::new();
    each_layer(ops, &mut |layer| made.push(layer.clone()));
    let was = |e: &EffectInstance| {
        let mut effects = comp.layers.iter().flat_map(worn);
        effects.find(|o| o.id == e.id)?.layer_ref("source")
    };
    each_stack(ops, &mut |effects| {
        for e in effects
            .iter_mut()
            .filter(|e| e.effect.match_name == "part_matte")
        {
            let (Some(old), Some(new)) = (was(e), e.layer_ref("source")) else {
                continue;
            };
            let pair = (comp.layers.iter().find(|l| l.id == old))
                .zip(made.iter().find(|l| l.id == new))
                .filter(|_| old != new);
            if let Some(pair) = pair {
                renumber(e, &numbers_between(doc, std::iter::once(pair)));
            }
        }
    });
}

fn each_layer(ops: &mut [Op], f: &mut dyn FnMut(&mut Layer)) {
    for op in ops {
        match op {
            Op::Batch { ops } => each_layer(ops, f),
            Op::AddLayer { layer, .. } => f(layer),
            Op::AddItem { item, .. } => {
                if let ProjectItem::Composition(comp) = &mut **item {
                    std::sync::Arc::make_mut(comp)
                        .layers
                        .iter_mut()
                        .for_each(&mut *f);
                }
            }
            _ => {}
        }
    }
}

fn each_stack(ops: &mut [Op], f: &mut dyn FnMut(&mut Vec<EffectInstance>)) {
    for op in ops {
        match op {
            Op::Batch { ops } => each_stack(ops, f),
            Op::SetLayerEffects { effects, .. } => f(effects),
            op => each_layer(std::slice::from_mut(op), &mut |l| each_stack_mut(l, f)),
        }
    }
}

fn numbers_between<'a>(
    doc: &Document,
    pairs: impl Iterator<Item = (&'a Layer, &'a Layer)>,
) -> std::collections::HashMap<u32, u32> {
    let mut numbers = std::collections::HashMap::new();
    for (old, new) in pairs {
        let (mut was, mut now) = (Vec::new(), Vec::new());
        parts_of(doc, old, &mut was);
        parts_of(doc, new, &mut now);
        numbers.extend(
            was.into_iter()
                .map(|p| p.0)
                .zip(now.into_iter().map(|p| p.0)),
        );
    }
    numbers
}

fn renumber(e: &mut EffectInstance, numbers: &std::collections::HashMap<u32, u32>) {
    if e.effect.match_name != "part_matte" {
        return;
    }
    for p in e.params.iter_mut().filter(|p| p.id == "parts") {
        if let EffectValue::Text(text) = &mut p.value {
            let kept: Vec<String> = parts_of_text(text)
                .into_iter()
                .map(|n| numbers.get(&n).copied().unwrap_or(n).to_string())
                .collect();
            *text = kept.join(" ");
        }
    }
}
