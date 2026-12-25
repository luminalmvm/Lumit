use super::LayerPixels;
use crate::decode::CompLayerPixels;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

const STEP: u32 = 32;

pub(super) fn footage_at<'a>(
    planned: &HashMap<Uuid, &'a CompLayerPixels>,
    shown: &HashMap<Uuid, &'a CompLayerPixels>,
    layer: &lumit_core::model::Layer,
    lt: f64,
    fps: f64,
) -> Option<&'a CompLayerPixels> {
    let frame = shown.get(&layer.id).copied()?;
    let Some(plan) = planned.get(&layer.id).copied() else {
        return Some(frame);
    };
    let tau = if matches!(layer.kind, lumit_core::model::LayerKind::Footage { .. })
        && layer
            .puppet
            .as_ref()
            .is_some_and(|p| p.reference_time.to_f64() == lt)
    {
        crate::plan::puppet_reference::moment(layer)?
    } else if clip_at(
        layer,
        lumit_core::time::layer_time(frame.at, layer.start_offset.0),
    )
    .is_some_and(|clip| {
        clip.puppet
            .as_ref()
            .is_some_and(|p| clip.place_start.to_f64() + p.reference_time.to_f64() == lt)
    }) {
        layer.start_offset.0.to_f64() + lt
    } else {
        return Some(frame);
    };
    Some(moment_at(plan, tau, 1.0 / fps.max(1.0)).unwrap_or(frame))
}

fn moment_at(frame: &CompLayerPixels, tau: f64, dt: f64) -> Option<&CompLayerPixels> {
    let offset = crate::plan::moments::moment_offset(tau, frame.at, dt);
    let mut moments = frame.shutter.iter();
    moments
        .find(|(o, _)| o.to_bits() == offset.to_bits())
        .and_then(|(_, m)| m.as_deref())
}

/// The meshes and factorisations every puppeted layer in the process shares
/// (docs/impl/puppet.md §1.4, §2.5). Both are keyed by content — the mesh by
/// the alpha it was built over, the factorisation by the mesh and the pin
/// structure — so a shared cache can only ever hand back the thing that would
/// have been computed, and a mesh costing up to 100 ms is built once rather
/// than once a frame.
static PUPPET: std::sync::LazyLock<lumit_core::puppet::PuppetCache> =
    std::sync::LazyLock::new(lumit_core::puppet::PuppetCache::new);

pub(super) fn clip_active(clip: &lumit_core::sequence::Clip) -> bool {
    !clip.paint.is_empty() || clip.puppet.is_some() || crate::puppet::previewing(clip.id).is_some()
}

pub(super) fn clip_reference<'a>(
    frame: Option<&'a CompLayerPixels>,
    layer: &lumit_core::model::Layer,
    clip: &lumit_core::sequence::Clip,
    dt: f64,
) -> Option<&'a CompLayerPixels> {
    let t = clip.place_start.to_f64() + clip.puppet.as_ref()?.reference_time.to_f64();
    moment_at(frame?, layer.start_offset.0.to_f64() + t, dt)
}

pub(super) fn clip_picture(
    mut picture: crate::overlap::Picture,
    clip: &lumit_core::sequence::Clip,
    lt: f64,
    reference: Option<&CompLayerPixels>,
) -> crate::overlap::Picture {
    use lumit_media::decode::PixelFormat;
    if !clip_active(clip) {
        return picture;
    }
    let (source, natural) = &mut picture;
    let local = lt - clip.place_start.to_f64();
    if let crate::draw::DrawSource::Nested {
        paint, paint_time, ..
    } = source
    {
        paint.clone_from(&clip.paint);
        *paint_time = local;
    }
    if let crate::draw::DrawSource::Pixels {
        rgba,
        tex_w,
        tex_h,
        format,
        ..
    } = source
    {
        let mut pixels = (
            std::mem::take(rgba),
            *tex_w,
            *tex_h,
            *natural,
            *format,
        );
        if !clip.paint.is_empty() {
            let mut bytes = pixels.0.into_bytes();
            let mut linear = (*format == PixelFormat::Srgb16)
                .then(|| lumit_media::decode::depth::linear_f32_of(&bytes));
            let paint = match *format {
                PixelFormat::Srgb16 | PixelFormat::LinearF32 => {
                    lumit_core::paint::apply_strokes_f32
                }
                PixelFormat::Srgb8 => lumit_core::paint::apply_strokes,
            };
            paint(
                linear
                    .as_deref_mut()
                    .unwrap_or_else(|| Arc::make_mut(&mut bytes).as_mut_slice()),
                *tex_w,
                *tex_h,
                f64::from(natural.0),
                f64::from(natural.1),
                &clip.paint,
                local,
            );
            if let Some(linear) = linear {
                bytes = Arc::new(lumit_media::decode::depth::srgb16_of_linear(&linear));
            }
            pixels.0 = bytes.into();
        }
        let reference = reference
            .and_then(|lp| {
                Some((
                    Arc::clone(lp.source.host()?).into(),
                    lp.width,
                    lp.height,
                    (lp.natural_w as f32, lp.natural_h as f32),
                    lp.format,
                ))
            })
            .unwrap_or_else(|| pixels.clone());
        apply_at(
            &mut pixels,
            clip.id,
            clip.puppet.as_deref(),
            (local, true),
            |_| Some(reference),
            true,
        );
        *rgba = pixels.0;
    }
    picture
}

fn clip_at(layer: &lumit_core::model::Layer, lt: f64) -> Option<&lumit_core::sequence::Clip> {
    let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind else {
        return None;
    };
    match lumit_core::sequence::shown_at(clips, lt) {
        lumit_core::sequence::Shown::One { clip, .. } => Some(clip),
        _ => None,
    }
}

pub(super) fn active(layer: &lumit_core::model::Layer, lt: f64) -> bool {
    layer.puppet.is_some()
        || crate::puppet::previewing(layer.id).is_some()
        || clip_at(layer, lt).is_some_and(|clip| {
            clip.puppet.is_some() || crate::puppet::previewing(clip.id).is_some()
        })
}

/// Warp one layer's own pixels through its puppet (docs/impl/puppet.md §3),
/// in place, at the paint/masks seam.
///
/// `solo_at` renders the layer alone at a layer time — the mesh is built over
/// that picture at the block's **reference time**, which is the alpha the pins
/// were placed on, never this frame's.
///
/// Every refusal here is a value and leaves the layer exactly as it was: no
/// pins, an empty picture at the reference time, a mesh too dense to build
/// (docs/14 §4).
pub(super) fn apply(
    pixels: &mut LayerPixels,
    layer: &lumit_core::model::Layer,
    (lt, shown): (f64, bool),
    solo_at: &impl Fn(&lumit_core::model::Layer, f64) -> Option<LayerPixels>,
) {
    if let Some(clip) = clip_at(layer, lt) {
        let start = clip.place_start.to_f64();
        apply_at(
            pixels,
            clip.id,
            clip.puppet.as_deref(),
            (lt - start, shown),
            |time| solo_at(layer, start + time),
            layer.puppet.is_none(),
        );
        if pixels.0.margin() != [0; 2] {
            return;
        }
    }
    apply_at(
        pixels,
        layer.id,
        layer.puppet.as_ref(),
        (lt, shown),
        |time| solo_at(layer, time),
        true,
    );
}

pub(super) fn apply_at(
    pixels: &mut LayerPixels,
    owner: Uuid,
    block: Option<&lumit_core::puppet::PuppetBlock>,
    (lt, shown): (f64, bool),
    reference_at: impl FnOnce(f64) -> Option<LayerPixels>,
    expand: bool,
) {
    let Some(block) = block else {
        if let Some((density, expansion)) = crate::puppet::previewing(owner).filter(|_| shown) {
            preview_puppet(pixels, owner, density, expansion);
        }
        return;
    };
    let (_, w, h, natural, _) = pixels;
    let (w, h, natural) = (*w, *h, *natural);
    let pins = block.pins_at(lt);
    // Nothing pinned warps nothing — unless a puppet tool is armed on this
    // layer, in which case the overlay still wants the mesh to aim the next pin
    // at, and the block's own reference time is where it is cut from.
    if pins.is_empty() && (!shown || crate::puppet::previewing(owner).is_none()) {
        return;
    }
    let nw = natural.0.round().max(1.0) as u32;
    let nh = natural.1.round().max(1.0) as u32;
    let Some((reference, rw, rh, _, rfmt)) = reference_at(block.reference_time.to_f64()) else {
        return;
    };
    // The reference frame is read for its alpha alone, at whichever width it
    // arrived at — the bitmap that comes out is a silhouette either way.
    let alpha = match rfmt {
        lumit_media::decode::PixelFormat::LinearF32 => {
            lumit_core::puppet::alpha_at_natural_f32(&reference, rw, rh, nw, nh)
        }
        lumit_media::decode::PixelFormat::Srgb8 => {
            lumit_core::puppet::alpha_at_natural(&reference, rw, rh, nw, nh)
        }
        lumit_media::decode::PixelFormat::Srgb16 => {
            let floats = lumit_media::decode::depth::f32_codes_of(&reference);
            lumit_core::puppet::alpha_at_natural_f32(&floats, rw, rh, nw, nh)
        }
    };
    let Ok(mesh) = PUPPET.mesh(&alpha, nw, nh, block.density, block.expansion) else {
        crate::puppet::forget(owner);
        return;
    };
    if pins.is_empty() {
        let deformed = mesh.vertices.clone();
        crate::puppet::publish(
            owner,
            crate::puppet::Ghost {
                mesh,
                deformed,
                inert: Vec::new(),
            },
        );
        return;
    }
    let factorisation = PUPPET.factorisation(&mesh, &pins);
    let solution = lumit_core::puppet::solve(&mesh, &pins, &factorisation);
    // What the Viewer's wireframe draws is the mesh that drew the pixels, not a
    // second copy of it (docs/impl/puppet.md §5): left here, read by the bridge.
    if shown {
        crate::puppet::publish(
            owner,
            crate::puppet::Ghost {
                mesh: Arc::clone(&mesh),
                deformed: solution.vertices.clone(),
                inert: solution.inert.clone(),
            },
        );
    }
    let margin = if expand {
        margin_of(&mesh, &solution, natural, (w, h))
    } else {
        [0; 2]
    };
    let deep = pixels.4 == lumit_media::decode::PixelFormat::Srgb16;
    let codes = deep.then(|| lumit_media::decode::depth::f32_codes_of(&pixels.0));
    let warp = match pixels.4 {
        lumit_media::decode::PixelFormat::Srgb8 => lumit_core::puppet::apply_puppet,
        _ => lumit_core::puppet::apply_puppet_f32,
    };
    let bent = warp(
        codes.as_ref().map_or(pixels.0.as_slice(), Vec::as_slice),
        (w, h),
        (f64::from(natural.0), f64::from(natural.1)),
        margin,
        &mesh,
        &solution,
    );
    if let Some(bent) = bent {
        let bent = if deep {
            lumit_media::decode::depth::srgb16_of_codes(&bent)
        } else {
            bent
        };
        pixels.0 = crate::draw::PicturePixels::from(Arc::new(bent)).with_margin(margin);
    }
}

/// The unmoved mesh of a layer a puppet tool is armed on but nobody has pinned,
/// published for the overlay alone (docs/impl/puppet.md §5).
///
/// The pixels are the layer's own, at this frame, already made — so this costs
/// one alpha lift and one *cached* mesh build and never a render. A mesh that
/// cannot be built (nothing at or above 10 % alpha) takes the layer's wireframe
/// away rather than leaving the last one lying over a picture it no longer fits;
/// that absence is what the first click reads as its refusal.
pub(super) fn preview_puppet(pixels: &LayerPixels, layer: Uuid, density: f64, expansion: f64) {
    let (rgba, w, h, natural, format) = pixels;
    let nw = natural.0.round().max(1.0) as u32;
    let nh = natural.1.round().max(1.0) as u32;
    let alpha = match format {
        lumit_media::decode::PixelFormat::Srgb8 => {
            lumit_core::puppet::alpha_at_natural(rgba, *w, *h, nw, nh)
        }
        lumit_media::decode::PixelFormat::LinearF32 => {
            lumit_core::puppet::alpha_at_natural_f32(rgba, *w, *h, nw, nh)
        }
        lumit_media::decode::PixelFormat::Srgb16 => {
            let floats = lumit_media::decode::depth::f32_codes_of(rgba);
            lumit_core::puppet::alpha_at_natural_f32(&floats, *w, *h, nw, nh)
        }
    };
    let Ok(mesh) = PUPPET.mesh(&alpha, nw, nh, density, expansion) else {
        crate::puppet::forget(layer);
        return;
    };
    let deformed = mesh.vertices.clone();
    crate::puppet::publish(
        layer,
        crate::puppet::Ghost {
            mesh,
            deformed,
            inert: Vec::new(),
        },
    );
}

fn margin_of(
    mesh: &lumit_core::puppet::PuppetMesh,
    solution: &lumit_core::puppet::PuppetSolution,
    natural: (f32, f32),
    (w, h): (u32, u32),
) -> [u32; 2] {
    let (nw, nh) = (f64::from(natural.0.max(1.0)), f64::from(natural.1.max(1.0)));
    let (sx, sy) = (f64::from(w) / nw, f64::from(h) / nh);
    let mut past = [0.0f64; 2];
    for ([x, y], [rx, ry]) in solution.vertices.iter().zip(&mesh.vertices) {
        if (x - rx).abs().max((y - ry).abs()) > 0.5 {
            past[0] = past[0].max(-x * sx).max((x - nw) * sx);
            past[1] = past[1].max(-y * sy).max((y - nh) * sy);
        }
    }
    let stepped = |past: f64| (past.ceil() as u32).div_ceil(STEP).saturating_mul(STEP);
    let room = lumit_core::largest_picture::room;
    let mut margin = [room(stepped(past[0]), w), room(stepped(past[1]), h)];
    let most = super::SHAPE_RASTER_PIXELS.max(f64::from(w) * f64::from(h));
    let area = |[x, y]: [u32; 2]| f64::from(w + x * 2) * f64::from(h + y * 2);
    while area(margin) > most {
        lumit_core::largest_picture::note_cut();
        margin = margin.map(|m| m / 2);
    }
    margin
}
