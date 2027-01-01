//! Particulate's Trails: each frame's particles drawn over the picture kept
//! from the frame before.
//!
//! A frame's picture is the walk from the layer's in point. The picture so far
//! is faded, zoomed and turned by one frame of the Trails rows, then that
//! frame's particles are drawn over it, read at that frame's own time through
//! the driver walk. Pictures are kept on the card every [`KEEP_EVERY`] frames
//! and at the last frame drawn, named by the walk, the frame and the raster,
//! so playing on draws one frame and scrubbing back a few. A kept picture is
//! only a shortcut: a frame reached from one is the frame walked from the
//! start.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use lumit_core::expression::ExpressionContext;
use lumit_core::fx::effects::particulate::Particulate as P;
use lumit_core::fx::params::Params;
use lumit_core::fx::points::trails::Trails;
use lumit_core::fx::points::{Projection, RenderMode};
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::LayerKind;
use lumit_gpu::fx::points_draw::{DrawPoint, FieldTest, PointsDrawOp, SpriteFit};
use lumit_gpu::fx::sprite_atlas::SpriteFrames;
use lumit_gpu::fx::stylise::TransformOp;
use lumit_gpu::fx::temporal::EchoOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::draw::{CompLayerDraw, DofInputDraw, LayerInputDraw};
use crate::fxops::CachedTex;
use crate::gpufx::AuxSlot;
use crate::sim::state_name;

type Tex = wgpu::Texture;

pub(crate) fn on_own_clock(
    doc: &Arc<lumit_core::model::Document>,
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    e: &lumit_core::model::EffectInstance,
    clone: (u32, u32),
    inset: [f32; 2],
) -> (Trails, f64) {
    let worn = lumit_core::planes::dressed::around(doc, comp.id, e.id);
    let found = || {
        let c = worn.comp(comp.id).filter(|_| !Arc::ptr_eq(&worn, doc))?;
        let l = c.layers.iter().find(|l| l.id == layer.id)?;
        let own = l.effects.iter().find(|own| own.id == e.id)?;
        let on = l.start_offset.0.to_f64() - layer.start_offset.0.to_f64();
        Some((carriage(&worn, c, l, own, clone, inset), on))
    };
    found().unwrap_or_else(|| (carriage(doc, comp, layer, e, clone, inset), 0.0))
}

pub(crate) fn carriage(
    doc: &Arc<lumit_core::model::Document>,
    comp: &lumit_core::model::Composition,
    layer: &lumit_core::model::Layer,
    e: &lumit_core::model::EffectInstance,
    clone: (u32, u32),
    inset: [f32; 2],
) -> Trails {
    use lumit_core::fx::points::stepped::{definition, target};
    let src = crate::sim::Source {
        doc,
        comp,
        layer,
        inst: e,
        clone: lumit_core::fx::drivers::NO_CLONE,
        dt: 0.0,
    };
    Trails {
        key: crate::sim::reads::key(&src, || definition(doc, comp, layer, e, target(comp, e))),
        doc: Arc::clone(doc),
        comp: comp.id,
        layer: layer.id,
        clone,
        inset,
        sprite: None,
        sim: lumit_core::fx::points::stepped::sim::wanted(e),
    }
}

/// `d` with each trail's Sprite layer named by the picture it stamps. The ops'
/// layer pictures and carriages are counted as `op_keys` counts them.
pub(crate) fn with_sprites(mut d: CompLayerDraw) -> CompLayerDraw {
    let (mut slot, mut sched) = (0, 0);
    for op in d.fx.iter() {
        let schema = op.def.schema();
        let picture = schema.layer_input().map(|_| (slot, slot += 1).0);
        let carried = lumit_core::fx::points::wants_carriage(op.def.signature())
            .then(|| (sched, sched += 1).0);
        let (Some(picture), Some(carried)) = (picture, carried) else {
            continue;
        };
        let Some(at) = schema.layer_inputs().position(|row| row == "sprite_layer") else {
            continue;
        };
        let rows = schema.layer_inputs().count();
        let sprites: Vec<&DofInputDraw> = match d.dof_inputs.get(picture) {
            Some(LayerInputDraw::Several(list)) => list
                .get(at)
                .into_iter()
                .chain(list.get(rows..).into_iter().flatten())
                .collect::<Vec<_>>(),
            one => one.filter(|_| at == 0).into_iter().collect(),
        }
        .into_iter()
        .filter_map(|s| match s {
            LayerInputDraw::Layer(input) => Some(input),
            _ => None,
        })
        .collect();
        let trails = d.points_schedules.get_mut(carried);
        if let (false, Some(trails)) = (sprites.is_empty(), trails.and_then(|s| s.trails.as_mut()))
        {
            trails.sprite = match sprites.as_slice() {
                [one] => sprite_name(one),
                many => many
                    .iter()
                    .map(|s| sprite_name(s))
                    .collect::<Option<Vec<u128>>>()
                    .map(|names| {
                        let mut h = blake3::Hasher::new();
                        for n in names {
                            h.update(&n.to_le_bytes());
                        }
                        let mut out = [0u8; 16];
                        out.copy_from_slice(&h.finalize().as_bytes()[..16]);
                        u128::from_le_bytes(out)
                    }),
            };
        }
    }
    d
}

/// A Sprite layer's picture named by what is in it: its pixels, or a
/// precomp's own frame name, with its stack and where it is set down. `None`
/// where something else goes into it that nothing here names.
fn sprite_name(d: &DofInputDraw) -> Option<u128> {
    if !d.graph_fx.is_empty()
        || !d.colour_tables.is_empty()
        || d.roto_mattes.iter().any(Option::is_some)
        || d.planes.iter().any(Option::is_some)
        || !d.points_schedules.is_empty()
        || !d.dof_inputs.is_empty()
        || !d.mattes.is_empty()
    {
        return None;
    }
    let mut h = blake3::Hasher::new();
    match (&d.resident, &d.nested) {
        (_, Some(nested)) => {
            h.update(&nested.key?.to_le_bytes());
            h.update(format!("{:?} {:?}", nested.background, nested.read).as_bytes());
            for stroke in &nested.paint {
                let ends = [&stroke.start, &stroke.end].map(|p| p.value_at(nested.paint_time));
                h.update(format!("{ends:?} {stroke:?}").as_bytes());
            }
            if let Some((cover, w, height)) = &nested.mask_cov {
                h.update(format!("mask {w} {height}").as_bytes());
                h.update(cover);
            }
        }
        (Some(input), _) => {
            h.update(&input.source_key.to_le_bytes());
            h.update(input.coverage.as_deref().unwrap_or_default());
        }
        (None, None) => match d.rgba.name() {
            Some(key) => {
                h.update(&key.to_le_bytes());
            }
            None => {
                h.update(&d.rgba);
            }
        },
    }
    h.update(format!("{:?} {:?}", d.flare_lens_files, d.mask_paths).as_bytes());
    h.update(&d.tex_w.to_le_bytes());
    h.update(&d.tex_h.to_le_bytes());
    h.update(format!("{:?} {:?}", d.format, d.colour_space).as_bytes());
    for v in d.natural {
        h.update(&v.to_le_bytes());
    }
    if let Some(place) = &d.place {
        for v in place.placed.iter().flatten().flatten() {
            h.update(&v.to_le_bytes());
        }
        for v in place.ground {
            h.update(&v.to_le_bytes());
        }
    }
    d.fx.feed_hash(&mut |b| {
        h.update(b);
    });
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    Some(u128::from_le_bytes(out))
}

pub(crate) const KEEP_EVERY: i64 = 8;

const KEPT_BYTES: usize = 512 << 20;

struct Store {
    ledger: Arc<lumit_budget::Ledger>,
    card: Weak<std::sync::atomic::AtomicU64>,
    pictures: lumit_cache::ByteLru<u128, CachedTex>,
    latest: HashMap<[u8; 32], i64>,
}

static KEPT: Mutex<Option<Store>> = Mutex::new(None);

/// Runs `f` on the store for `ctx`'s card. Another card starts it afresh.
fn with_store<R>(ctx: &GpuContext, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut slot = KEPT.lock().ok()?;
    if !slot
        .as_ref()
        .is_some_and(|s| Arc::ptr_eq(&s.ledger, ctx.ledger()))
    {
        let mut pictures = lumit_cache::ByteLru::new(KEPT_BYTES);
        pictures.account_against(Arc::clone(ctx.ledger()), lumit_budget::Tier::Vram);
        *slot = Some(Store {
            ledger: Arc::clone(ctx.ledger()),
            card: ctx.card(),
            pictures,
            latest: HashMap::new(),
        });
    }
    slot.as_mut().map(f)
}

fn drop_if(gone: impl Fn(&Store) -> bool) {
    if let Ok(mut slot) = KEPT.lock() {
        if slot.as_ref().is_some_and(gone) {
            *slot = None;
        }
    }
}

pub(crate) fn let_go() {
    drop_if(|_| true);
}

pub(crate) fn let_go_on(ctx: &GpuContext) {
    drop_if(|s| Arc::ptr_eq(&s.ledger, ctx.ledger()));
}

pub(crate) fn let_go_of_closed() {
    drop_if(|s| s.card.strong_count() == 0);
}

pub(crate) fn kept(ctx: &GpuContext, walk: &[u8; 32], frame: i64, from: i64) -> Option<(i64, Tex)> {
    with_store(ctx, |s| {
        let mut latest = s.latest.get(walk).copied().filter(|l| *l <= frame);
        let mut k = frame.div_euclid(KEEP_EVERY) * KEEP_EVERY;
        loop {
            let at = match latest {
                Some(l) if l >= k => {
                    latest = None;
                    l
                }
                _ => {
                    k -= KEEP_EVERY;
                    k + KEEP_EVERY
                }
            };
            if at < from {
                return None;
            }
            if let Some(t) = s.pictures.get(&state_name(walk, at)) {
                return Some((at, t.0.clone()));
            }
        }
    })
    .flatten()
}

/// Keep `tex` as `walk`'s picture at `frame`: for good, or as the latest,
/// which the next latest replaces.
pub(crate) fn keep(ctx: &GpuContext, walk: &[u8; 32], frame: i64, tex: &Tex, sticky: bool) {
    if crate::nearest::active() {
        return;
    }
    let taken = with_store(ctx, |s| {
        if !sticky {
            if let Some(old) = s.latest.insert(*walk, frame) {
                if old != frame && old % KEEP_EVERY != 0 {
                    s.pictures.remove(&state_name(walk, old));
                }
            }
        }
        s.pictures
            .insert(state_name(walk, frame), CachedTex(tex.clone()))
    });
    // The store holds it past the frame now, so the frame stops paying for it.
    if taken == Some(true) {
        ctx.hand_off_vram(u64::from(tex.width()) * u64::from(tex.height()) * 8);
    }
}

struct Frame {
    points: Vec<DrawPoint>,
    feather: f32,
    projection: Option<[[f32; 4]; 3]>,
    /// How much of the picture before is left, and the inverse affine it is
    /// sampled through. `None` keeps nothing.
    carry: Option<(f32, [f32; 4], [f32; 2])>,
    seed: u32,
}

fn frame_at(
    trails: &Trails,
    effect: uuid::Uuid,
    lt: f64,
    dt: f64,
    px_scale: f32,
    streak: bool,
) -> Option<Frame> {
    let doc = &trails.doc;
    let comp = doc.comp(trails.comp)?;
    let layer = comp.layers.iter().find(|l| l.id == trails.layer)?;
    let inst = layer.effects.iter().find(|e| e.id == effect)?;
    let tc = lt + layer.start_offset.0.to_f64();
    let context = Arc::new(ExpressionContext {
        document: Arc::clone(doc),
        comp: Some(comp.id),
        layer: Some(layer.id),
        comp_time: tc,
        current_depth: 0,
        inputs: None,
    });
    let audio = crate::audio_tap::DocumentAudio::new(doc, comp, tc);
    let driven = |id: &str| {
        lumit_core::fx::drivers::driven_param(
            &layer.graph,
            effect,
            id,
            (lt, lt),
            Arc::clone(&context),
            Some(&audio),
        )
    };
    let row = |id: &str, or: f64| -> f32 {
        driven(id)
            .or_else(|| inst.float_at_with_context(id, lt, Arc::clone(&context)))
            .unwrap_or(or) as f32
    };
    let stream = lumit_core::fx::drivers::effect_stream_in(
        &layer.graph,
        effect,
        lt,
        Arc::clone(&context),
        Some(&audio),
        Projection::FLAT,
        None,
        trails.clone,
    )
    .unwrap_or_default()
    .rescaled(px_scale);
    // The camera at this frame, moved by the room the picture has, as the
    // draw builder moves it.
    let projection = crate::build::points_projection(doc, comp, layer, tc, lt, context.clone());
    let projection = if trails.inset == [0.0; 2] {
        projection
    } else {
        Some(projection.unwrap_or_default().moved_by(trails.inset))
    }
    .map(|p| p.rescaled(px_scale));
    let back = if streak {
        row("streak_length", 0.02).max(0.0)
    } else {
        0.0
    };
    let fade = (row("persistence", 0.0) / 100.0)
        .clamp(0.0, 1.0)
        .powf(dt as f32);
    let grow = (1.0 + row("zoom", 0.0) / 100.0).max(0.0).powf(dt as f32);
    let turn = row("turn", 0.0) * dt as f32;
    // Zoom and Turn go about the emitter, where it is drawn.
    let at = [
        row("position_x", 960.0) * px_scale,
        row("position_y", 540.0) * px_scale,
        row("position_z", 0.0) * px_scale,
    ];
    let centre = projection.map_or([at[0], at[1]], |p| p.apply(at).0);
    let carry = (fade > 0.0)
        .then(|| {
            lumit_core::fx::maths::transform_inverse(centre, centre, [grow; 2], turn, [0.0; 2])
        })
        .flatten()
        .map(|(m, off)| (fade, m, off));
    Some(Frame {
        points: crate::gpufx::stream_points(&stream, back),
        feather: (row("feather", 100.0) / 100.0).clamp(0.0, 1.0),
        projection: projection.map(|p| p.m),
        carry,
        seed: driven("seed")
            .map(lumit_core::model::EffectParam::whole_seed)
            .or_else(|| inst.seed_at("seed", lt))
            .unwrap_or(0),
    })
}

fn blank(fx: &FxEngine, ctx: &GpuContext, like: &Tex, w: u32, h: u32) -> Tex {
    fx.transform(
        ctx,
        like,
        w,
        h,
        None,
        &TransformOp {
            m: [1.0, 0.0, 0.0, 1.0],
            off: [0.0; 2],
            opacity: 0.0,
            mix: 1.0,
            edge: 0,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn one(
    fx: &FxEngine,
    ctx: &GpuContext,
    like: &Tex,
    w: u32,
    h: u32,
    before: Option<&Tex>,
    f: &Frame,
    (sprite, frames): (Option<&Tex>, SpriteFrames),
) -> Tex {
    let base = match (before, f.carry) {
        (Some(b), Some((opacity, m, off))) => fx.transform(
            ctx,
            b,
            w,
            h,
            None,
            &TransformOp {
                m,
                off,
                opacity,
                mix: 1.0,
                edge: 0,
            },
        ),
        _ => blank(fx, ctx, like, w, h),
    };
    let out = fx.points_draw_runs(
        ctx,
        &base,
        w,
        h,
        &[(
            PointsDrawOp {
                points: &f.points,
                feather: f.feather,
                mix: 1.0,
                projection: f.projection,
                field: FieldTest::None,
                seed: f.seed,
                mode: u32::from(sprite.is_some()),
                sprite,
            },
            SpriteFit {
                frames,
                ..Default::default()
            },
        )],
    );
    ctx.recycle(base);
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    fx: &FxEngine,
    ctx: &GpuContext,
    input: &Tex,
    w: u32,
    h: u32,
    p: Params<'_>,
    aux: AuxSlot<'_>,
    trails: &Trails,
) -> Tex {
    if trails.sim {
        return crate::sim::draw(fx, ctx, input, w, h, p, aux, trails);
    }
    let inst = P::read(p);
    let style = inst.draw_style();
    let px_scale = P::px_scale_of(p);
    let (effect, _) = aux.op();
    let t = aux.schedule().map_or(0.0, |s| s.t);
    let Some(comp) = trails.doc.comp(trails.comp) else {
        return input.clone();
    };
    let Some(layer) = comp.layers.iter().find(|l| l.id == trails.layer) else {
        return input.clone();
    };
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    if t.is_nan() || t < 0.0 {
        return input.clone();
    }
    let (target, _) = lumit_core::fx::points::schedule::frame_at(t, dt);
    let from = target
        .saturating_sub(lumit_core::fx::points::schedule::MAX_SCAN_FRAMES)
        .max(0);
    let streak = style.mode == RenderMode::Streak;
    // A ready-made Sprite shape stands in for the layer, and names the walk by
    // which shape it is.
    let (preset, ready_made) = crate::gpufx_particulate::Particulate::preset_sprite(fx, ctx, p);
    let pictures = if ready_made || style.mode != RenderMode::Sprite {
        Vec::new()
    } else {
        crate::gpufx_particulate::sprite_pictures(aux)
    };
    let (atlas, frames) = crate::gpufx_particulate::sprite_atlas(fx, ctx, &pictures, p);
    let sprite = if ready_made {
        preset.as_ref()
    } else {
        atlas.as_ref().or(pictures.first().copied())
    };
    let preset_name = ready_made.then_some([
        inst.render.sprite_shape,
        inst.render.sprite_star_points as u32,
    ]);
    // A walk that started late is not the walk from the in point. Every frame
    // is stamped with the sprite as it is now, so a sprite walk is named by
    // that picture, and keeps nothing when the picture has no name.
    let keeps = from == 0 && (sprite.is_none() || ready_made || trails.sprite.is_some());

    // The walk's name: what it reads, the raster it is drawn at, and the
    // camera a 3D layer is seen through.
    let walk = {
        let mut h_ = blake3::Hasher::new();
        h_.update(b"trails/");
        h_.update(&trails.key);
        h_.update(&w.to_le_bytes());
        h_.update(&h.to_le_bytes());
        h_.update(&px_scale.to_le_bytes());
        for v in trails.inset {
            h_.update(&v.to_le_bytes());
        }
        h_.update(&trails.clone.0.to_le_bytes());
        h_.update(&trails.clone.1.to_le_bytes());
        if let Some(name) = preset_name {
            h_.update(b"sprite shape/");
            for v in name {
                h_.update(&v.to_le_bytes());
            }
        } else if let Some(name) = trails.sprite.filter(|_| sprite.is_some()) {
            h_.update(&name.to_le_bytes());
        }
        if layer.switches.three_d {
            for cam in comp
                .layers
                .iter()
                .filter(|l| matches!(l.kind, LayerKind::Camera { .. }))
            {
                for id in std::iter::once(cam.id)
                    .chain(lumit_core::model::layer_parent_chain(comp, cam.id))
                {
                    if let Some(one) = comp.layers.iter().find(|l| l.id == id) {
                        lumit_core::feed_json::feed_json(&mut h_, one);
                    }
                }
            }
        }
        *h_.finalize().as_bytes()
    };

    let (mut frame, mut picture) = match keeps.then(|| kept(ctx, &walk, target, from)).flatten() {
        Some((k, tex)) => (k, Some(tex)),
        None => (from - 1, None),
    };
    let start = frame;
    // Whether `picture` is in the store, so never handed back.
    let mut held = picture.is_some();
    while frame < target {
        // A frame nobody wants any more stops here, and keeps where it got to.
        if crate::cancel::requested() {
            crate::cancel::cut_short();
            break;
        }
        let k = frame + 1;
        let Some(made) = frame_at(trails, effect, k as f64 * dt, dt, px_scale, streak) else {
            break;
        };
        let next = one(
            fx,
            ctx,
            input,
            w,
            h,
            picture.as_ref(),
            &made,
            (sprite, frames),
        );
        if let Some(old) = picture.take().filter(|_| !held) {
            ctx.recycle(old);
        }
        held = false;
        frame = k;
        if keeps && k % KEEP_EVERY == 0 {
            keep(ctx, &walk, k, &next, true);
            held = true;
            // A long walk hands its work over as it goes, so the card is not
            // left holding every picture it passed.
            ctx.flush();
        }
        picture = Some(next);
    }
    if let Some(last) = picture
        .as_ref()
        .filter(|_| keeps && frame > start && frame % KEEP_EVERY != 0)
    {
        keep(ctx, &walk, frame, last, false);
        held = true;
    }
    let Some(mut shown) = picture.filter(|_| frame == target) else {
        return input.clone();
    };
    if t - target as f64 * dt > 1e-9 {
        if let Some(made) = frame_at(trails, effect, t, dt, px_scale, streak) {
            let over = fx.points_draw_runs(
                ctx,
                &shown,
                w,
                h,
                &[(
                    PointsDrawOp {
                        points: &made.points,
                        feather: made.feather,
                        mix: 1.0,
                        projection: made.projection,
                        field: FieldTest::None,
                        seed: made.seed,
                        mode: u32::from(sprite.is_some()),
                        sprite,
                    },
                    SpriteFit {
                        frames,
                        ..Default::default()
                    },
                )],
            );
            if !held {
                ctx.recycle(shown);
            }
            shown = over;
            held = false;
        }
    }
    // The kept picture goes over the layer's, by Echo's In front.
    let mut weights = [0.0; 16];
    weights[0] = 1.0;
    let out = fx.echo(
        ctx,
        input,
        &[(-1, &shown)],
        w,
        h,
        None,
        &EchoOp {
            weights,
            mode: 1,
            mix: style.mix,
            start: 1.0,
        },
    );
    if !held {
        ctx.recycle(shown);
    }
    if let Some(atlas) = atlas {
        ctx.recycle(atlas);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::draw::NestedInputDraw;

    #[test]
    fn a_precomp_sprite_is_named_by_its_mask_and_paint() {
        let sprite = |mask: Option<u8>, end: Option<f64>| {
            let stroke = end.map(|end| {
                serde_json::from_value(serde_json::json!({
                    "id": uuid::Uuid::nil(), "name": "Brush", "points": [[0.0, 0.0], [9.0, 0.0]],
                    "colour": lumit_core::model::LinearColour::BLACK, "width": 4.0,
                    "hardness": 1.0, "opacity": 100.0, "mode": "Paint", "end": end,
                }))
                .unwrap()
            });
            let nested = NestedInputDraw {
                width: 4,
                height: 4,
                background: [0.0; 4],
                draws: Default::default(),
                camera: None,
                key: Some(1),
                px_per_metre: 1.0,
                read: None,
                trace_layers: false,
                paint: stroke.into_iter().collect(),
                paint_time: 0.0,
                mask_cov: mask.map(|v| (Arc::new(vec![v; 16]).into(), 4, 4)),
            };
            sprite_name(&DofInputDraw {
                resident: None,
                rgba: Default::default(),
                tex_w: 4,
                tex_h: 4,
                format: lumit_media::decode::PixelFormat::Srgb8,
                fx: Default::default(),
                colour_tables: Vec::new(),
                flare_lens_files: Vec::new(),
                roto_mattes: Vec::new(),
                planes: Vec::new(),
                nested: Some(Box::new(nested)),
                colour_space: None,
                natural: [4.0, 4.0],
                place: None,
                graph_fx: Vec::new(),
                points_schedules: Vec::new(),
                mask_paths: Vec::new(),
                dof_inputs: Vec::new(),
                mattes: Vec::new(),
                moment: false,
            })
            .unwrap()
        };
        let names = [
            sprite(None, None),
            sprite(Some(255), None),
            sprite(Some(90), None),
            sprite(None, Some(100.0)),
            sprite(None, Some(50.0)),
        ];
        for (n, name) in names.iter().enumerate() {
            assert!(!names[..n].contains(name), "{n}: {names:?}");
        }
    }
}
