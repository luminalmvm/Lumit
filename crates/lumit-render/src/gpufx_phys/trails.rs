use std::sync::{Arc, Mutex, Weak};

use lumit_core::fx::effects::particulate::Particulate as P;
use lumit_core::fx::params::Params;
use lumit_core::fx::points::trails::Trails;
use lumit_core::fx::points::Projection;
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::Document;
use lumit_gpu::fx::stylise::TransformOp;
use lumit_gpu::fx::temporal::EchoOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::sprites::Sprite;
use super::Rows;
use crate::gpufx::AuxSlot;
use crate::sim::Source;
use crate::trails::{keep, kept, KEEP_EVERY};

type Tex = wgpu::Texture;

#[must_use]
pub(crate) fn wanted(p: Params<'_>) -> bool {
    let inst = P::read(p);
    inst.motion.persistence > 0.0 && !inst.in_scene && crate::realise::scene::earlier().is_none()
}

type NamedScene = (Weak<Document>, Uuid, [u8; 32]);

static SCENE: Mutex<Option<NamedScene>> = Mutex::new(None);

fn scene_name(src: &Source<'_>) -> [u8; 32] {
    let own = src
        .doc
        .comp(src.comp.id)
        .is_some_and(|c| std::ptr::eq(c, src.comp));
    let same = |known: &Weak<Document>| std::ptr::eq(known.as_ptr(), Arc::as_ptr(src.doc));
    let known = SCENE.lock().ok().filter(|_| own).and_then(|slot| {
        slot.as_ref()
            .filter(|(doc, comp, _)| *comp == src.comp.id && same(doc))
            .map(|(_, _, name)| *name)
    });
    known.unwrap_or_else(|| {
        let mut n = blake3::Hasher::new_derive_key("lumit physical trails scene 1");
        lumit_core::feed_json::feed_json(&mut n, src.comp);
        lumit_core::feed_json::feed_json(&mut n, &src.doc.colour_mixing);
        if let Some(rate) = src.comp.motion_blur.drawn {
            n.update(b"drawn/");
            n.update(&rate.num().to_le_bytes());
            n.update(&rate.den().to_le_bytes());
        }
        let name = *n.finalize().as_bytes();
        if let Some(mut slot) = SCENE.lock().ok().filter(|_| own) {
            *slot = Some((Arc::downgrade(src.doc), src.comp.id, name));
        }
        name
    })
}

fn walk_name(
    src: &Source<'_>,
    pictures: [Option<u128>; 2],
    shape: Option<[u32; 2]>,
    (w, h): (u32, u32),
    (px_scale, shift): (f32, [f32; 2]),
) -> [u8; 32] {
    let mut n = blake3::Hasher::new_derive_key("lumit physical trails 4");
    n.update(&crate::sim::phys::name_of(src));
    n.update(&scene_name(src));
    n.update(src.layer.id.as_bytes());
    n.update(src.inst.id.as_bytes());
    n.update(&w.to_le_bytes());
    n.update(&h.to_le_bytes());
    for v in [px_scale, shift[0], shift[1]] {
        n.update(&v.to_le_bytes());
    }
    for name in pictures {
        n.update(&[u8::from(name.is_some())]);
        n.update(&name.unwrap_or(0).to_le_bytes());
    }
    for v in shape.unwrap_or_default() {
        n.update(&v.to_le_bytes());
    }
    *n.finalize().as_bytes()
}

#[allow(clippy::too_many_arguments)]
fn one(
    fx: &FxEngine,
    ctx: &GpuContext,
    (w, h): (u32, u32),
    (px_scale, shift, frame): (f32, [f32; 2], Option<[f32; 4]>),
    aux: AuxSlot<'_>,
    src: &Source<'_>,
    (before, carry): (Option<&Tex>, bool),
    lt: f64,
    sprite: Option<&Sprite>,
) -> Option<Tex> {
    let mut inst = src.inputs(lt)?.rows;
    inst.mix = 100.0;
    inst.composite_on_original = true;
    inst.render.particle_blend = 0;
    let moved = Projection::FLAT.moved_by(shift);
    let rows = Rows {
        inst,
        s: inst.physical_settings(1.0),
        ppm: inst.physical_time.pixels_per_metre * px_scale,
        px_scale,
        projection: Some(moved.m),
        frame,
        sprite,
    };
    let dt = src.dt as f32;
    let m = &inst.motion;
    let e = &inst.physical_emitter;
    let centre = [
        e.emitter_position_x * px_scale + shift[0],
        e.emitter_position_y * px_scale + shift[1],
    ];
    let fade = (m.persistence / 100.0).clamp(0.0, 1.0).powf(dt);
    let grow = (1.0 + m.zoom / 100.0).max(0.0).powf(dt);
    let held =
        lumit_core::fx::maths::transform_inverse(centre, centre, [grow; 2], m.turn * dt, [0.0; 2]);
    let owned = match (before, carry, held) {
        (Some(_), false, _) => None,
        (Some(b), true, Some((m, off))) if fade > 0.0 => Some(fx.transform(
            ctx,
            b,
            w,
            h,
            None,
            &TransformOp {
                m,
                off,
                opacity: fade,
                mix: 1.0,
                edge: 0,
            },
        )),
        _ => Some(fx.particulate_clear(ctx, w, h)),
    };
    let base = owned.as_ref().or(before)?;
    let walked = crate::sim::phys::walked_at(ctx, src, lt, crate::sim::phys::emitter_picture(aux));
    let out = walked
        .and_then(|walked| super::draw_with(fx, ctx, base, (w, h), &rows, aux, src, &walked, lt));
    if let Some(owned) = owned {
        ctx.recycle(owned);
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    fx: &FxEngine,
    ctx: &GpuContext,
    input: &Tex,
    (w, h): (u32, u32),
    p: Params<'_>,
    aux: AuxSlot<'_>,
    src: &Source<'_>,
    carried: &Trails,
    t: f64,
) -> Option<Tex> {
    let inst = P::read(p);
    let px_scale = P::px_scale_of(p);
    let sprite = super::sprites::prepare(fx, ctx, p, aux)?;
    let shift = aux
        .schedule()
        .and_then(|s| s.projection)
        .map_or([0.0; 2], |p| [p.m[0][3], p.m[1][3]])
        .map(|v| (v * px_scale).round());
    let dt = src.dt;
    if t.is_nan() || t < 0.0 {
        return None;
    }
    let (target, _) = lumit_core::fx::points::schedule::frame_at(t, dt);
    let from = target
        .saturating_sub(lumit_core::fx::points::schedule::MAX_SCAN_FRAMES)
        .max(0);
    let named = sprite.is_none() || inst.sprite_shape_key().is_some() || carried.sprite.is_some();
    let from_layer = crate::sim::phys::emitter_picture(aux)
        .filter(|_| crate::sim::phys::reads_map(src, target))
        .map(|picture| picture.name);
    let mut keeps = from == 0 && named && from_layer.is_none_or(|name| name.is_some());
    let pictures = [carried.sprite, from_layer.flatten()];
    let shape = inst
        .sprite_shape_key()
        .map(|(_, points)| [inst.render.sprite_shape, points]);
    let walk = walk_name(src, pictures, shape, (w, h), (px_scale, shift));
    let placed = (px_scale, shift, lumit_core::fx::schema::frame_rect(p));
    let (mut frame, mut picture) = match keeps.then(|| kept(ctx, &walk, target, from)).flatten() {
        Some((k, tex)) => (k, Some(tex)),
        None => (from - 1, None),
    };
    let start = frame;
    let mut held = picture.is_some();
    while frame < target {
        if crate::cancel::requested() {
            crate::cancel::cut_short();
            break;
        }
        let k = frame + 1;
        let refused = ctx.frames_undrawable();
        let made = one(
            fx,
            ctx,
            (w, h),
            placed,
            aux,
            src,
            (picture.as_ref(), true),
            k as f64 * dt,
            sprite.as_ref(),
        );
        let Some(next) = made else {
            break;
        };
        if crate::cancel::is_short() {
            ctx.recycle(next);
            break;
        }
        keeps &= ctx.frames_undrawable() == refused;
        if let Some(old) = picture.take().filter(|_| !held) {
            ctx.recycle(old);
        }
        held = false;
        frame = k;
        if keeps && k % KEEP_EVERY == 0 {
            keep(ctx, &walk, k, &next, true);
            held = true;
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
    let mut shown = picture.filter(|_| frame == target)?;
    if t - target as f64 * dt > 1e-9 {
        let over = one(
            fx,
            ctx,
            (w, h),
            placed,
            aux,
            src,
            (Some(&shown), false),
            t,
            sprite.as_ref(),
        );
        if let Some(over) = over {
            if !held {
                ctx.recycle(shown);
            }
            shown = over;
            held = false;
        }
    }
    let clear = (!inst.composite_on_original).then(|| fx.particulate_clear(ctx, w, h));
    let mut weights = [0.0; 16];
    weights[0] = 1.0;
    let out = fx.echo(
        ctx,
        clear.as_ref().unwrap_or(input),
        &[(-1, &shown)],
        w,
        h,
        None,
        &EchoOp {
            weights,
            mode: 1,
            mix: (inst.mix / 100.0).clamp(0.0, 1.0),
            start: 1.0,
        },
    );
    if !held {
        ctx.recycle(shown);
    }
    if let Some(clear) = clear {
        ctx.recycle(clear);
    }
    Some(out)
}
