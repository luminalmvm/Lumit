use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use lumit_core::anim::Property;
use lumit_core::edits::base_layer;
use lumit_core::mask::Mask;
use lumit_core::model::{FootageItem, Layer, LayerKind, MediaRef, ProjectItem, TransformGroup};
use lumit_core::shape::geometry::{transform_path, Affine};
use uuid::Uuid;

use super::paths::affine;
use super::{Sx, LIMITS};
use crate::import::assets::unique;
use crate::LottieError;

pub(super) fn pictures(beside: PathBuf, lost: Arc<AtomicBool>) -> usvg::ImageHrefResolver<'static> {
    let spent = AtomicU64::new(0);
    let linked = move |href: &str| {
        let linked = Path::new(href);
        let inside = linked
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        if !inside {
            return None;
        }
        let left = LIMITS.bytes.saturating_sub(spent.load(Ordering::Relaxed));
        let data = lumit_ingress::read_capped(&beside.join(linked), left).ok()?;
        spent.fetch_add(data.len() as u64, Ordering::Relaxed);
        raster(Arc::new(data))
    };
    let told = Arc::clone(&lost);
    let tell = |found: Option<usvg::ImageKind>, lost: &AtomicBool| {
        lost.fetch_or(found.is_none(), Ordering::Relaxed);
        found
    };
    usvg::ImageHrefResolver {
        resolve_data: Box::new(move |_: &str, data: Arc<Vec<u8>>, _: &usvg::Options| {
            tell(raster(data), &lost)
        }),
        resolve_string: Box::new(move |href: &str, _: &usvg::Options| {
            tell(
                linked(&lumit_ingress::unescape(href)).or_else(|| linked(href)),
                &told,
            )
        }),
    }
}

fn raster(data: Arc<Vec<u8>>) -> Option<usvg::ImageKind> {
    match imagesize::image_type(&data).ok()? {
        imagesize::ImageType::Jpeg => Some(usvg::ImageKind::JPEG(data)),
        imagesize::ImageType::Png => Some(usvg::ImageKind::PNG(data)),
        imagesize::ImageType::Gif => Some(usvg::ImageKind::GIF(data)),
        imagesize::ImageType::Webp => Some(usvg::ImageKind::WEBP(data)),
        _ => None,
    }
}

pub(super) struct Picture {
    pub(super) image: usvg::Image,
    pub(super) fade: f64,
    pub(super) clips: Vec<Vec<Mask>>,
}

pub(super) fn picture_layer(
    cx: &mut Sx,
    image: &usvg::Image,
    fade: f64,
    mut masks: Vec<Mask>,
) -> Result<Option<Layer>, LottieError> {
    cx.pictures += 1;
    let fallback = format!("Image {}", cx.pictures);
    let name = cx.name(image.id(), fallback);
    let place = cx.comp.layer(&name);
    if !image.is_visible() {
        return Ok(None);
    }
    let (data, ext) = match image.kind() {
        usvg::ImageKind::PNG(d) => (d, "png"),
        usvg::ImageKind::JPEG(d) => (d, "jpg"),
        usvg::ImageKind::GIF(d) => (d, "gif"),
        usvg::ImageKind::WEBP(d) => (d, "webp"),
        usvg::ImageKind::SVG(_) => {
            cx.left_out(&place, "SVG picture");
            return Ok(None);
        }
    };
    cx.budget.take_bytes(data.len() as u64)?;
    let Ok(pixels) = imagesize::blob_size(data) else {
        cx.left_out(&place, "Picture");
        return Ok(None);
    };
    let (pw, ph) = (pixels.width as f64, pixels.height as f64);
    let size = image.size();
    if pw < 1.0 || ph < 1.0 {
        return Ok(None);
    }

    let file = unique(&cx.folder, &cx.files, &safe_name(&name, ext), data);
    cx.files.push((file.clone(), data.to_vec()));
    let path = file.to_string_lossy().into_owned();
    let item = Uuid::now_v7();
    cx.made.push(ProjectItem::Footage(FootageItem {
        id: item,
        name: name.clone(),
        media: MediaRef {
            relative_path: path.clone(),
            absolute_path: path,
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        sequence: None,
        source_layer: None,
        interpretation: lumit_core::interpretation::Interpretation::default(),
        extra: serde_json::Map::new(),
    }));

    let fit = Affine([
        f64::from(size.width()) / pw,
        0.0,
        0.0,
        f64::from(size.height()) / ph,
        0.0,
        0.0,
    ]);
    let [a, b, c, d, e, f] = fit.then(&affine(image.abs_transform())).0;
    let sx = (a * a + b * b).sqrt();
    let det = a * d - b * c;
    let sy = if sx > 1e-12 { det / sx } else { 0.0 };
    let skew = if sx > 1e-12 {
        (a * c + b * d) / sx
    } else {
        0.0
    };
    if skew.abs() > 1e-6 * sy.abs().max(1.0) {
        cx.approximated(&place, "Skew");
    }
    if sx > 1e-12 {
        let (cos, sin) = (a / sx, b / sx);
        let onto = Affine([a, b, -sy * sin, sy * cos, e, f]).inverse();
        for mask in &mut masks {
            mask.path = transform_path(&mask.path, &onto);
        }
    }
    let transform = TransformGroup {
        position_x: Property::fixed(e),
        position_y: Property::fixed(f),
        scale_x: Property::fixed(sx * 100.0),
        scale_y: Property::fixed(sy * 100.0),
        rotation: Property::fixed(b.atan2(a).to_degrees()),
        opacity: Property::fixed(fade * 100.0),
        ..TransformGroup::default()
    };
    let mut layer = base_layer(name, LayerKind::Footage { item }, cx.length, transform);
    layer.masks = masks;
    Ok(Some(layer))
}

fn safe_name(name: &str, ext: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.trim_matches('_').is_empty() {
        safe = String::from("image");
    }
    format!("{safe}.{ext}")
}
