//! The GPU half of an LFX effect: its passes, run in order on the frame batch.
//!
//! **In plain terms.** `lumit_core::fx::lfx` keeps the table of installed
//! effects and their shaders read and wrapped. This draws them: one dispatch
//! per pass, each pass's picture handed to the passes after it, the last one
//! mixed against the input by the effect's Mix row. Anything that stops an
//! effect drawing (missing, refused, will not compile, switched off) leaves
//! the picture as it came in, and [`status`] says which.

use std::sync::Mutex;

use lumit_core::fx::effects::custom_shader as cs;
use lumit_core::fx::lfx::{self, LfxEffect, LfxError};
use lumit_core::fx::{params::Params, registry::EffectDef};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use super::{AuxSlot, CustomShader, GpuEffect};

type Tex = wgpu::Texture;

/// Install one effect and register it in both tables: its pass here first,
/// then its def in the catalogue, so no catalogue entry is ever without its
/// pass. On a rescan the def and pass are already there and only the shader
/// is replaced. What the extension scan calls for every effect it finds.
///
/// # Errors
/// What [`lfx::install`] refuses.
pub fn register(effect: LfxEffect) -> Result<&'static dyn EffectDef, LfxError> {
    let def = lfx::install(effect)?;
    let name = def.schema().match_name;
    if super::gpu_effect(name).is_none() {
        super::register_gpu_effect(Box::leak(Box::new(LfxPass(name))));
    }
    lumit_core::fx::catalogue::BUILTIN_DEFS.register(def);
    Ok(def)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LfxStatus {
    Draws,
    Missing {
        extension: String,
    },
    /// The graphics device was lost twice while it ran.
    SwitchedOff,
    Refused(String),
    WontCompile(String),
}

/// What the panel shows beside an LFX effect, as `shader_status` is for the
/// Custom shader. Compiles once per distinct shader.
#[must_use]
pub fn status(match_name: &str) -> LfxStatus {
    let Some(entry) = lfx::installed(match_name) else {
        return LfxStatus::Missing {
            extension: lfx::extension_of(match_name)
                .unwrap_or(match_name)
                .to_owned(),
        };
    };
    if entry.built.is_off() {
        return LfxStatus::SwitchedOff;
    }
    let program = match &entry.built.program {
        Ok(program) => *program,
        Err(refusal) => return LfxStatus::Refused(refusal.to_string()),
    };
    match compiled(entry.key_hash, program) {
        Some(why) => LfxStatus::WontCompile(why),
        None => LfxStatus::Draws,
    }
}

fn compiled(key: u64, program: &lumit_core::fx::shader::ShaderProgram) -> Option<String> {
    static SEEN: Mutex<Vec<(u64, Option<String>)>> = Mutex::new(Vec::new());
    if let Some((_, why)) = SEEN.lock().ok()?.iter().find(|(k, _)| *k == key) {
        return why.clone();
    }
    let why = program
        .passes
        .iter()
        .find_map(|(_, text)| lumit_gpu::fx::custom_shader::validate(text).err())
        .map(|message| program.remap_error(&message));
    if let Ok(mut seen) = SEEN.lock() {
        seen.push((key, why.clone()));
    }
    why
}

/// Strike every LFX effect's and Custom shader's program this device was running when it was lost, in
/// frames that never finished: one of them may be why. Called when a lost
/// device is noticed.
pub fn strike_in_flight(ctx: &GpuContext) {
    for key in ctx.take_in_flight() {
        if lfx::built(key).is_some() {
            lfx::strike(key);
        } else {
            lumit_core::fx::shader::strike(key);
        }
    }
}

struct LfxPass(&'static str);

impl GpuEffect for LfxPass {
    fn match_name(&self) -> &'static str {
        self.0
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        // Missing or switched off at resolve (no hash), off since, a lost
        // device or a refused shader: the input unchanged, never a fault.
        if ctx.device_lost() {
            return tex.clone();
        }
        // The shader the frame was resolved with, not whatever a rescan has
        // installed since, so the program always matches the bag's rows.
        let Some(key) = cs::hash_in(p) else {
            return tex.clone();
        };
        let Some(built) = lfx::built(key).filter(|b| !b.is_off()) else {
            return tex.clone();
        };
        let Ok(program) = built.program.as_ref().map(|p| *p) else {
            return tex.clone();
        };
        // Every pipeline before any dispatch, so a pass that will not compile
        // costs nothing.
        let mut pipelines = Vec::with_capacity(program.passes.len());
        for (i, (_, text)) in program.passes.iter().enumerate() {
            match fx.lfx_pipeline(ctx, text, i + 1 == program.passes.len()) {
                Ok(pipeline) => pipelines.push(pipeline),
                Err(_) => return tex.clone(),
            }
        }
        let (instance, lt) = aux.op();
        let seed = (instance.as_u128() as u64 ^ (instance.as_u128() >> 64) as u64) as u32;
        let input2 = aux.layer_input();
        let [fx0, fy0, fw, fh] =
            lumit_core::fx::schema::frame_rect(p).unwrap_or([0.0, 0.0, w as f32, h as f32]);
        let mix = (p.float(lumit_core::fx::schema::MIX_ID, 100.0) / 100.0).clamp(0.0, 1.0);
        // A backdrop effect on its own layer's picture fades from that picture
        // over the composite below, so at Mix 0 the layer is drawn as it was.
        let own = input2.filter(|_| mix < 1.0 && p.int(lfx::OWN_PICTURE, 0) == 1);
        let params = program.pack(p);
        let passes = built.passes();
        ctx.note_in_flight(key);
        let mut done: Vec<Tex> = Vec::with_capacity(passes.len());
        for (i, ((_, scale), pipeline)) in passes.iter().zip(&pipelines).enumerate() {
            let last = i + 1 == passes.len();
            let size = |n: u32| ((n as f32 * scale).round() as u32).max(1);
            // Passes before the last are kept as they come; the last is the
            // effect's output, mixed by its Mix row.
            let header = CustomShader::header(
                [fx0 as u32, fy0 as u32],
                [fw as u32, fh as u32],
                [w, h],
                p.float(cs::COMP_SCALE, 1.0),
                lt,
                seed,
                if last && own.is_none() { mix } else { 1.0 },
                false,
                input2.is_some(),
            );
            let before: Vec<Option<&Tex>> = done.iter().map(Some).collect();
            let out = fx.lfx_pass(
                ctx,
                (pipeline, last),
                tex,
                None,
                input2,
                &before,
                size(w),
                size(h),
                &header,
                &params,
            );
            done.push(out);
        }
        let out = done.pop().unwrap_or_else(|| tex.clone());
        for intermediate in done {
            ctx.recycle(intermediate);
        }
        let Some(picture) = own else {
            return out;
        };
        // The effect's output, faded towards the picture laid over the
        // composite below.
        const UNDER: &str = r"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    let s = lumit_sample2(uv);
    return s + lumit_orig(uv) * (1.0 - s.a);
}
";
        let Ok(under) = lumit_core::fx::shader::program_for(UNDER) else {
            return out;
        };
        let Ok((pipeline, _)) = fx.shader_pipeline(ctx, 0, &under.assembled) else {
            return out;
        };
        let header = CustomShader::header(
            [fx0 as u32, fy0 as u32],
            [fw as u32, fh as u32],
            [w, h],
            1.0,
            lt,
            seed,
            1.0 - mix,
            false,
            true,
        );
        let blended = fx.custom_shader(
            ctx,
            &pipeline,
            &out,
            tex,
            None,
            Some(picture),
            w,
            h,
            &header,
            &under.pack(p),
        );
        if out != *tex {
            ctx.recycle(out);
        }
        blended
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::anim::Property;
    use lumit_core::model::{
        Composition, Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour,
        ProjectItem, SolidDef, Switches, TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
    use std::sync::Arc;
    use uuid::Uuid;

    const W: u32 = 8;
    const H: u32 = 8;

    const TWO_PASS: &str = r"
fn half(uv: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(uv.x, uv.y, lumit_sample(uv).b, 1.0);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let h = lumit_read(pass_half, uv);
    return vec4<f32>(h.rgb, lumit_sample(uv).a);
}
";

    fn effect(id: &str, shader: &str, passes: &[(&str, f32)]) -> LfxEffect {
        LfxEffect {
            extension: "test".into(),
            id: id.into(),
            label: "Two pass".into(),
            category: "Stylise".into(),
            version: 1,
            api: 1,
            passes: passes
                .iter()
                .map(|(name, scale)| lfx::LfxPass {
                    name: (*name).into(),
                    scale: *scale,
                })
                .collect(),
            input: None,
            backdrop: false,
            same_read: false,
            shader: shader.into(),
        }
    }

    /// The shader's own bilinear read, on the CPU: `tw` by `th` texels of
    /// RGBA, read at uv the way `lumit_bilinear` reads a texture of that size.
    fn bilinear(t: &[f32], tw: u32, th: u32, uv: [f32; 2]) -> [f32; 4] {
        let f = [uv[0] * tw as f32 - 0.5, uv[1] * th as f32 - 0.5];
        let base = [f[0].floor(), f[1].floor()];
        let frac = [f[0] - base[0], f[1] - base[1]];
        let clamp = |v: f32, n: u32| (v as i32).clamp(0, n as i32 - 1) as u32;
        let (x0, x1) = (clamp(base[0], tw), clamp(base[0] + 1.0, tw));
        let (y0, y1) = (clamp(base[1], th), clamp(base[1] + 1.0, th));
        let at = |x: u32, y: u32, c: usize| t[((y * tw + x) * 4) as usize + c];
        let mut out = [0.0; 4];
        for (c, slot) in out.iter_mut().enumerate() {
            let top = at(x0, y0, c) + (at(x1, y0, c) - at(x0, y0, c)) * frac[0];
            let bottom = at(x0, y1, c) + (at(x1, y1, c) - at(x0, y1, c)) * frac[0];
            *slot = top + (bottom - top) * frac[1];
        }
        out
    }

    #[test]
    fn a_two_pass_effect_draws_what_its_passes_say() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        let fx = ctx.fx();
        let def = register(effect(
            "two_pass",
            TWO_PASS,
            &[("half", 0.5), ("shade", 1.0)],
        ))
        .expect("it installs");
        assert_eq!(status(def.schema().match_name), LfxStatus::Draws);

        let src: Vec<f32> = (0..(W * H * 4))
            .map(|i| match i % 4 {
                3 => 1.0,
                _ => (i % 13) as f32 / 13.0,
            })
            .collect();
        let inst =
            lumit_core::fx::builtins::instantiate(def.schema().match_name).expect("instantiates");
        assert_eq!(
            inst.effect.namespace,
            lumit_core::model::EffectNamespace::Lfx
        );
        let ops = lumit_core::fx::resolved::resolve_stack(
            std::slice::from_ref(&inst),
            0.0,
            1000.0,
            1.0,
            &lumit_core::fx::markers::MarkerContext::NONE,
            Arc::new(lumit_core::expression::ExpressionContext::detached()),
        );
        let out = crate::fxops::run_ops(
            fx,
            &ctx,
            lumit_gpu::fx::common::upload_linear_f32(&ctx, &src, W, H),
            W,
            H,
            &ops,
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &crate::fxops::Side::NONE,
            &[],
            None,
            None,
        );
        let got = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, W, H).expect("readback");

        let (hw, hh) = (W / 2, H / 2);
        let mut half = Vec::new();
        for y in 0..hh {
            for x in 0..hw {
                let uv = [(x as f32 + 0.5) / hw as f32, (y as f32 + 0.5) / hh as f32];
                let c = bilinear(&src, W, H, uv);
                half.extend_from_slice(&[uv[0], uv[1], c[2], 1.0]);
            }
        }
        for y in 0..H {
            for x in 0..W {
                let uv = [(x as f32 + 0.5) / W as f32, (y as f32 + 0.5) / H as f32];
                let want = bilinear(&half, hw, hh, uv);
                let i = ((y * W + x) * 4) as usize;
                for c in 0..3 {
                    assert!(
                        (got[i + c] - want[c]).abs() < 3e-3,
                        "pixel {x},{y} channel {c}: {} vs {}",
                        got[i + c],
                        want[c]
                    );
                }
                assert!((got[i + 3] - 1.0).abs() < 1e-3, "alpha is the input's");
            }
        }
    }

    fn layer(kind: LayerKind) -> Layer {
        Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "plate".into(),
            kind,
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(10, 1).unwrap()),
            start_offset: CompTime(Rational::ZERO),
            transform: TransformGroup::default(),
            matte: None,
            parent: None,
            label: 0,
            volume_db: Property::zero(),
            pan: Property::zero(),
            audio_only: false,
            audio_streams: Default::default(),
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            tracking: Default::default(),
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        }
    }

    fn project(effects: Vec<EffectInstance>) -> (Document, Uuid) {
        let def = Uuid::now_v7();
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "grey".into(),
            colour: LinearColour([0.25, 0.4, 0.6, 1.0]),
            width: 32,
            height: 32,
            extra: serde_json::Map::new(),
        }));
        let mut plate = layer(LayerKind::Solid { def });
        plate.effects = effects;
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "Comp".into(),
            width: 32,
            height: 32,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![plate],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (doc, id)
    }

    fn effects_of(doc: &Document) -> Vec<EffectInstance> {
        doc.items
            .iter()
            .find_map(|item| match item {
                ProjectItem::Composition(c) => Some(c.layers[0].effects.clone()),
                _ => None,
            })
            .expect("the comp")
    }

    #[test]
    fn a_missing_lfx_effect_opens_draws_nothing_and_keeps_its_values() {
        // Built from the Custom shader's rows, then renamed: what a project
        // made on a machine with the Tape extension would hold.
        let mut missing =
            lumit_core::fx::builtins::instantiate("custom_shader").expect("a built-in");
        missing.effect.namespace = lumit_core::model::EffectNamespace::Lfx;
        missing.effect.match_name = lfx::match_name("nowhere", "tape");
        missing.effect.version = 3;
        missing.params.push(lumit_core::model::EffectParam::new(
            "wobble",
            EffectValue::Float(Property::fixed(0.7)),
        ));
        for p in &mut missing.params {
            if p.id == "mix" {
                p.value = EffectValue::Float(Property::fixed(40.0));
            }
        }
        missing
            .extra
            .insert("kept".into(), serde_json::json!({ "by": "a newer Lumit" }));
        assert!(!lfx::is_installed(&missing.effect.match_name));
        assert!(matches!(
            status(&missing.effect.match_name),
            LfxStatus::Missing { extension } if extension == "nowhere"
        ));

        let (doc, comp) = project(vec![missing.clone()]);
        let dir = tempfile::tempdir().expect("a temp folder");
        let first = dir.path().join("missing.lum");
        lumit_project::save(&doc, &first).expect("it saves");
        let (opened, _) = lumit_project::open(&first).expect("it opens");
        let second = dir.path().join("again.lum");
        lumit_project::save(&opened, &second).expect("it saves again");
        let (again, _) = lumit_project::open(&second).expect("it opens again");
        assert_eq!(effects_of(&opened), vec![missing.clone()]);
        assert_eq!(effects_of(&again), vec![missing]);

        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let (plain, plain_comp) = project(Vec::new());
        let (with, ..) = r
            .render_rgba(&Arc::new(opened), comp, 0, 1.0)
            .expect("it renders");
        let (without, ..) = r
            .render_rgba(&Arc::new(plain), plain_comp, 0, 1.0)
            .expect("the control renders");
        assert_eq!(with, without, "a missing effect leaves the picture alone");
    }
    #[test]
    fn a_backdrop_effect_at_mix_0_leaves_its_layer_alone() {
        const MAGENTA: &str = r"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(1.0, 0.0, 1.0, 1.0);
}
";
        let mut glass = effect("backdrop_zero", MAGENTA, &[]);
        glass.input = Some(lfx::LfxInput {
            label: "Shape".into(),
            kind: lfx::LfxInputKind::Image,
        });
        glass.backdrop = true;
        let def = register(glass).expect("it installs");
        let mut glass =
            lumit_core::fx::builtins::instantiate(def.schema().match_name).expect("instantiates");
        for p in &mut glass.params {
            if p.id == "mix" {
                p.value = EffectValue::Float(Property::fixed(0.0));
            }
        }
        let worn = |name: &str| lumit_core::fx::builtins::instantiate(name).expect("a built-in");
        let own = vec![worn("invert"), worn("stroke")];
        let scene = |effects: Vec<EffectInstance>| {
            let (mut doc, id) = project(effects);
            let mut round = lumit_core::mask::Mask::rectangle(3.0, 3.0, 6.0, 6.0);
            round.mode = lumit_core::mask::MaskMode::None;
            let ground = Uuid::now_v7();
            for item in &mut doc.items {
                match item {
                    ProjectItem::Solid(solid) => (solid.width, solid.height) = (12, 12),
                    ProjectItem::Composition(comp) => {
                        let layers = &mut Arc::make_mut(comp).layers;
                        layers[0].masks = vec![round.clone()];
                        layers.push(layer(LayerKind::Solid { def: ground }));
                    }
                    _ => {}
                }
            }
            doc.items.push(ProjectItem::Solid(SolidDef {
                id: ground,
                name: "ground".into(),
                colour: LinearColour([0.8, 0.5, 0.1, 1.0]),
                width: 32,
                height: 32,
                extra: serde_json::Map::new(),
            }));
            (Arc::new(doc), id)
        };
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let (doc, comp) = scene([own.clone(), vec![glass]].concat());
        let (with, ..) = r.render_rgba(&doc, comp, 0, 1.0).expect("it renders");
        let (doc, comp) = scene(own);
        let (without, ..) = r
            .render_rgba(&doc, comp, 0, 1.0)
            .expect("the control renders");
        let off = with
            .iter()
            .zip(&without)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap_or(u8::MAX);
        assert!(off <= 1, "off by {off}");
    }

    #[test]
    fn an_lfx_effect_takes_its_own_matte_and_leaves_the_next_ones() {
        const DARKER: &str = r"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    let c = lumit_sample(uv);
    return vec4<f32>(c.rgb * 0.25, c.a);
}
";
        let def = register(effect("matte_darker", DARKER, &[])).expect("it installs");
        let (black, white) = (Uuid::now_v7(), Uuid::now_v7());
        let fx = |name: &str, matte: Option<Uuid>| {
            let mut fx = lumit_core::fx::builtins::instantiate(name).expect("instantiates");
            let row = fx
                .params
                .iter_mut()
                .find(|p| p.id == lumit_core::fx::schema::MATTE_PARAM)
                .expect("a fresh instance carries Matte");
            row.value = EffectValue::Layer(matte);
            fx
        };
        let darker = |matte| fx(def.schema().match_name, matte);
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let mut drawn = |effects: Vec<EffectInstance>| {
            let (mut doc, id) = project(effects);
            for (matte, level) in [(black, 0.0), (white, 1.0)] {
                let solid = Uuid::now_v7();
                doc.items.push(ProjectItem::Solid(SolidDef {
                    id: solid,
                    name: "matte".into(),
                    colour: LinearColour([level, level, level, 1.0]),
                    width: 32,
                    height: 32,
                    extra: serde_json::Map::new(),
                }));
                let mut plate = layer(LayerKind::Solid { def: solid });
                plate.id = matte;
                plate.switches.visible = false;
                for item in &mut doc.items {
                    if let ProjectItem::Composition(comp) = item {
                        Arc::make_mut(comp).layers.push(plate.clone());
                    }
                }
            }
            r.render_rgba(&Arc::new(doc), id, 0, 1.0)
                .expect("it renders")
                .0
        };
        let plain = drawn(Vec::new());
        let dark = drawn(vec![darker(None)]);
        assert_ne!(dark, plain);
        assert_eq!(drawn(vec![darker(Some(black))]), plain);
        assert_eq!(drawn(vec![darker(Some(white))]), dark);
        assert_eq!(
            drawn(vec![darker(None), fx("invert", Some(black))]),
            dark,
            "the Invert below keeps its own Matte"
        );
    }

    #[test]
    fn an_lfx_effect_blends_with_its_input() {
        const GREY: &str = r"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(0.5, 0.5, 0.5, 1.0);
}
";
        let def = register(effect("blend_grey", GREY, &[])).expect("it installs");
        assert!(def.schema().blend(), "the Blend row is there");
        let grey = |mode: u32| {
            let mut fx = lumit_core::fx::builtins::instantiate(def.schema().match_name)
                .expect("instantiates");
            let blend = fx
                .params
                .iter_mut()
                .find(|p| p.id == lumit_core::fx::schema::BLEND_PARAM)
                .expect("a fresh instance carries Blend");
            blend.value = EffectValue::Choice(mode);
            let (doc, comp) = project(vec![fx]);
            (Arc::new(doc), comp)
        };
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let centre = |rgba: &[u8]| {
            let i = ((16 * 32 + 16) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let (doc, comp) = grey(0);
        let (normal, ..) = r.render_rgba(&doc, comp, 0, 1.0).expect("Normal renders");
        let (doc, comp) = grey(2);
        let (multiply, ..) = r.render_rgba(&doc, comp, 0, 1.0).expect("Multiply renders");
        let enc = lumit_core::pixels::srgb_encode;
        // One step either way: a software rasteriser rounds the grey a step
        // off the card's.
        for got in centre(&normal) {
            assert!(
                (i16::from(got) - i16::from(enc(0.5))).abs() <= 1,
                "Normal is the grey: got {got}"
            );
        }
        let want = [enc(0.125), enc(0.2), enc(0.3)];
        for (got, want) in centre(&multiply).iter().zip(want) {
            assert!(
                (i16::from(*got) - i16::from(want)).abs() <= 1,
                "Multiply: got {got} want {want}"
            );
        }
    }

    /// Colorama, as the Siceliot extension ships it, on the grey plate:
    /// a phase of zero lands on the top of the wheel and Phase shift turns it
    /// anticlockwise, Modify None leaves the plate, Negative from Red gives
    /// the red back as grey, a Pixel selection that matches nothing changes
    /// nothing, Alpha ramp lays its white over the plate (Composite over
    /// layer), and the defaults read Intensity off the display values into
    /// the hue wheel.
    /// Guards wrong pixels.
    #[test]
    fn colorama_reads_a_phase_and_paints_the_cycle() {
        const SHADER: &str =
            include_str!("../../../lumit-extensions/builtin/siceliot/colorama.wgsl");
        let mut colorama = effect("colorama_test", SHADER, &[]);
        colorama.category = "Colour".into();
        colorama.input = Some(lfx::LfxInput {
            label: "Add phase".into(),
            kind: lfx::LfxInputKind::Image,
        });
        let def = register(colorama).expect("it installs");
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        // Mesa's software rasteriser (llvmpipe, as on CI) loses the device
        // while it compiles this kernel. A card draws it.
        if lumit_gpu::adapter_summary().is_some_and(|summary| summary.contains("(Cpu,")) {
            return;
        }
        let mut render = |rows: &[(&str, EffectValue)]| {
            let mut fx = lumit_core::fx::builtins::instantiate(def.schema().match_name)
                .expect("instantiates");
            for (id, value) in rows {
                match fx.params.iter_mut().find(|p| p.id == *id) {
                    Some(p) => p.value = value.clone(),
                    None => fx
                        .params
                        .push(lumit_core::model::EffectParam::new(*id, value.clone())),
                }
            }
            let (doc, comp) = project(vec![fx]);
            let (rgba, ..) = r
                .render_rgba(&Arc::new(doc), comp, 0, 1.0)
                .expect("it renders");
            let i = ((16 * 32 + 16) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let near = |got: [u8; 3], want: [u8; 3], what: &str| {
            for (g, w) in got.iter().zip(want) {
                assert!(
                    (i16::from(*g) - i16::from(w)).abs() <= 2,
                    "{what}: got {got:?} want {want:?}"
                );
            }
        };
        let zero = ("get_phase_from", EffectValue::Choice(9));
        near(
            render(std::slice::from_ref(&zero)),
            [255, 0, 0],
            "a phase of zero is red",
        );
        let enc = lumit_core::pixels::srgb_encode;
        near(
            render(&[zero.clone(), ("modify", EffectValue::Choice(1))]),
            [enc(0.6), enc(0.25), enc(0.25)],
            "Modify Hue turns the plate red",
        );
        let turned = ("phase_shift", EffectValue::Float(Property::fixed(120.0)));
        near(
            render(&[zero, turned]),
            [0, 0, 255],
            "a third of a turn on, anticlockwise, is blue",
        );
        let plate = [enc(0.25), enc(0.4), enc(0.6)];
        near(
            render(&[("modify", EffectValue::Choice(10))]),
            plate,
            "Modify None leaves the plate",
        );
        near(
            render(&[
                ("palette", EffectValue::Choice(3)),
                ("get_phase_from", EffectValue::Choice(1)),
            ]),
            [enc(0.25); 3],
            "Negative from Red gives the red as grey",
        );
        near(
            render(&[("matching_mode", EffectValue::Choice(1))]),
            plate,
            "a selection that matches nothing changes nothing",
        );
        // Intensity of the display values: 0.642, so 0.358 clockwise round the
        // wheel: between green (33.3 %) and cyan (50 %), 15 % of the way.
        near(
            render(&[]),
            [0, 255, 38],
            "the defaults paint the hue wheel",
        );
        // Alpha ramp there is white at 0.358 opacity, laid over the plate.
        let over = |c: f32| enc(0.358 + c * 0.642);
        near(
            render(&[("palette", EffectValue::Choice(1))]),
            [over(0.25), over(0.4), over(0.6)],
            "Alpha ramp is laid over the layer",
        );
    }

    /// Particulate's Composite on original: on, its layer's own picture is
    /// under the particles; off, the layer is clear where no particle is and
    /// the comp's black shows. The emitter sits at a 1080p centre, outside
    /// this small comp, so no particle lands on the pixel read. Kept with the
    /// plate this module already builds. Guards a solid that should vanish.
    #[test]
    fn particulate_off_its_original_leaves_the_layer_clear() {
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let mut render = |on: bool| {
            let mut fx = lumit_core::fx::builtins::instantiate("particulate").expect("a built-in");
            let row = fx
                .params
                .iter_mut()
                .find(|p| p.id == "composite_on_original")
                .expect("the row");
            row.value = EffectValue::Bool(on);
            let (doc, comp) = project(vec![fx]);
            let (rgba, ..) = r
                .render_rgba(&Arc::new(doc), comp, 0, 1.0)
                .expect("it renders");
            let i = ((16 * 32 + 16) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let enc = lumit_core::pixels::srgb_encode;
        assert_eq!(render(true), [enc(0.25), enc(0.4), enc(0.6)], "the plate");
        assert_eq!(render(false), [0, 0, 0], "the comp's black");
    }

    /// Gradient's Paint under a Blend that reads the layer: particles drawn
    /// on nothing, then a Gradient in Colour. Whole frame paints the clear
    /// part too, opaque, and with nothing there to blend with it shows as
    /// itself; Inside layer paints only where the layer has pixels and the
    /// white comp shows.
    /// Guards a background that should stay clear.
    #[test]
    fn a_gradient_inside_its_layer_keeps_the_clear_part_clear() {
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let mut render = |paint: u32| {
            let mut sparks =
                lumit_core::fx::builtins::instantiate("particulate").expect("a built-in");
            for p in &mut sparks.params {
                if p.id == "composite_on_original" {
                    p.value = EffectValue::Bool(false);
                }
            }
            let mut ramp = lumit_core::fx::builtins::instantiate("gradient").expect("a built-in");
            for p in &mut ramp.params {
                match p.id.as_str() {
                    "paint" => p.value = EffectValue::Choice(paint),
                    "blend" => p.value = EffectValue::Choice(24),
                    _ => {}
                }
            }
            let (mut doc, comp) = project(vec![sparks, ramp]);
            for item in &mut doc.items {
                if let ProjectItem::Composition(c) = item {
                    let c = Arc::make_mut(c);
                    c.background = LinearColour([1.0, 1.0, 1.0, 1.0]);
                }
            }
            let (rgba, ..) = r
                .render_rgba(&Arc::new(doc), comp, 0, 1.0)
                .expect("it renders");
            let i = ((16 * 32 + 16) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        assert_eq!(render(1), [250; 3], "Whole frame: the gradient itself");
        assert_eq!(render(0), [255, 255, 255], "Inside layer: the comp shows");
    }

    #[test]
    fn stripes_reads_the_same_columns_on_every_card() {
        const SHADER: &str =
            include_str!("../../../lumit-extensions/builtin/siceliot/stripes.wgsl");
        const COLUMNS: &str = r"
fn shade(uv: vec2<f32>) -> vec4<f32> {
    let x = floor(lumit_px(uv).x);
    return vec4<f32>(vec3<f32>((x % 16.0 + 2.0) / 20.0), 1.0);
}
";
        let columns = register(effect("columns_test", COLUMNS, &[])).expect("it installs");
        let stripes = register(effect("stripes_test", SHADER, &[])).expect("it installs");
        let Ok(mut r) = crate::headless::HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return;
        };
        let make = |name| lumit_core::fx::builtins::instantiate(name).expect("instantiates");
        let shade = |x: i32| (x.rem_euclid(16) + 2) as f32 / 20.0;
        for width in [1i32, 3, 5, 7] {
            let mut lines = make(stripes.schema().match_name);
            let wide = EffectValue::Float(Property::fixed(f64::from(width)));
            let row = lumit_core::model::EffectParam::new("width", wide);
            lines.params.push(row);
            let (mut doc, comp) = project(vec![make(columns.schema().match_name), lines]);
            for item in &mut doc.items {
                match item {
                    ProjectItem::Solid(s) => s.width = 1920,
                    ProjectItem::Composition(c) => Arc::make_mut(c).width = 1920,
                    _ => {}
                }
            }
            let (rgba, w, _) = r
                .render_rgba(&Arc::new(doc), comp, 0, 1.0)
                .expect("it renders");
            assert_eq!(w, 1920);
            for x in 0..1920i32 {
                let past = 2 * (x - 960) + 1 + width;
                let from = x - width * past.div_euclid(2 * width);
                let want = if width > 1 && past.rem_euclid(2 * width) == 0 {
                    (shade(from) + shade(from + width)) / 2.0
                } else {
                    shade(from)
                };
                let want = i16::from(lumit_core::pixels::srgb_encode(want));
                let got = i16::from(rgba[((16 * 1920 + x) * 4) as usize]);
                assert!((got - want).abs() <= 1, "{width}, {x}: {got} not {want}");
            }
        }
    }
}
