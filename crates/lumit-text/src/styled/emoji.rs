use super::shape::{Setting, Shaped};
use super::{DrawSettings, Face, Fill, LocationRef, Path, Size, Transform};
use lumit_core::text::{emoji::presentation, Caps};
use skrifa::{raw::TableProvider, GlyphId, MetadataProvider};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use unicode_segmentation::UnicodeSegmentation;
use zeno::{Command, Point};

pub(super) fn mixed(
    setting: &Setting<'_, '_>,
    chars: &[char],
    rtl: Option<bool>,
) -> Option<Shaped> {
    let line: String = chars.iter().collect();
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut i = 0;
    for cluster in line.graphemes(true) {
        let end = i + cluster.chars().count();
        if presentation(cluster) {
            if start < i {
                ranges.push((start, i, false));
            }
            ranges.push((i, end, true));
            start = end;
        }
        i = end;
    }
    if ranges.is_empty() {
        return None;
    }
    if start < i {
        ranges.push((start, i, false));
    }
    let backwards = rtl.unwrap_or(false);
    if backwards {
        ranges.reverse();
    }
    let mut out = Shaped {
        backwards,
        glyphs: Vec::new(),
        spans: Vec::new(),
        pen: 0.0,
    };
    for (a, b, emoji) in ranges {
        let slice = chars.get(a..b)?;
        let mut run = if emoji {
            let shape = |family: &str| {
                let face = crate::fonts::emoji(family);
                let fallback = Setting {
                    shaper: harfrust::ShaperFont::new(&face.shaper),
                    features: Vec::new(),
                    caps: Caps::Normal,
                    size: setting.size,
                    emoji_family: "",
                    own_emoji: None,
                    unit: setting.size / f32::from(face.shaper.units_per_em()).max(1.0),
                    script_scale: setting.script_scale,
                    scale: setting.scale,
                    tracking: setting.tracking,
                    lift: setting.lift,
                    upright: setting.upright,
                };
                let mut run = fallback.run(slice, Some(false));
                for g in &mut run.glyphs {
                    g.emoji = Some(face.clone());
                }
                run
            };
            let own = setting.own_emoji.and_then(|face| {
                let run = setting.run(slice, Some(false));
                drawn_by(face, &run).then_some(run)
            });
            let run = own.unwrap_or_else(|| shape(setting.emoji_family));
            if !setting.emoji_family.is_empty()
                && (run.glyphs.is_empty() || run.glyphs.iter().any(|g| g.glyph == 0))
            {
                shape("")
            } else {
                run
            }
        } else {
            setting.run(slice, rtl)
        };
        for g in &mut run.glyphs {
            g.ch += a;
            g.x += out.pen;
        }
        out.glyphs.extend(run.glyphs);
        out.spans.extend(
            run.spans
                .into_iter()
                .map(|(ch, x, y)| (ch + a, x + out.pen, y + out.pen)),
        );
        out.pen += run.pen;
    }
    if backwards {
        out.spans.sort_by_key(|s| s.0);
    }
    Some(out)
}

pub(super) enum Art {
    Layers(Vec<(Vec<Command>, [u8; 4])>),
    Pixels(Bitmap),
    Mono(Vec<Command>),
}

const KEPT_BYTES: usize = 32 << 20;

struct Kept {
    _face: Arc<Face>,
    art: Option<Arc<Art>>,
    used: u64,
}

#[derive(Default)]
struct Images {
    kept: HashMap<(usize, u32), Kept>,
    bytes: usize,
    clock: u64,
}

fn images() -> MutexGuard<'static, Images> {
    static IMAGES: LazyLock<Mutex<Images>> = LazyLock::new(Mutex::default);
    IMAGES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn art(face: &Arc<Face>, id: u32) -> Option<Arc<Art>> {
    let key = (Arc::as_ptr(face) as usize, id);
    {
        let mut images = images();
        images.clock += 1;
        let clock = images.clock;
        if let Some(kept) = images.kept.get_mut(&key) {
            kept.used = clock;
            return kept.art.clone();
        }
    }
    let art = Art::load(face, id).map(Arc::new);
    let mut images = images();
    let used = images.clock;
    let kept = Kept {
        _face: Arc::clone(face),
        art: art.clone(),
        used,
    };
    images.bytes += kept.bytes();
    if let Some(was) = images.kept.insert(key, kept) {
        images.bytes -= was.bytes();
    }
    while images.bytes > KEPT_BYTES && images.kept.len() > 1 {
        let oldest = (images.kept.iter())
            .filter(|(k, _)| **k != key)
            .min_by_key(|(_, kept)| kept.used)
            .map(|(k, _)| *k);
        let Some(gone) = oldest.and_then(|k| images.kept.remove(&k)) else {
            break;
        };
        images.bytes -= gone.bytes();
    }
    art
}

impl Kept {
    fn bytes(&self) -> usize {
        let path = |p: &Vec<Command>| std::mem::size_of_val(p.as_slice());
        let art = match self.art.as_deref() {
            None => 0,
            Some(Art::Layers(layers)) => layers.iter().map(|(p, _)| path(p)).sum(),
            Some(Art::Pixels(image)) => image.rgba.len(),
            Some(Art::Mono(p)) => path(p),
        };
        art + std::mem::size_of::<Self>()
    }
}

fn drawn_by(face: &Face, run: &Shaped) -> bool {
    let Some(font) = face.font() else {
        return false;
    };
    let outlines = font.outline_glyphs();
    !run.glyphs.is_empty()
        && (run.glyphs.iter())
            .all(|g| g.glyph != 0 && outlines.get(GlyphId::new(g.glyph)).is_some())
}

impl Art {
    pub(super) fn draw(
        &self,
        rgba: &mut [u8],
        scratch: &mut Vec<u8>,
        dims: (u32, u32),
        matrix: Transform,
        opacity: f32,
        blur: f32,
    ) {
        if blur.is_finite() && blur >= 0.5 {
            scratch.resize(rgba.len(), 0);
            if let Some(rect) = self.colour(scratch, dims, matrix, opacity) {
                crate::blur::blur_over(scratch, rgba, dims, rect, blur);
            }
        } else {
            self.colour(rgba, dims, matrix, opacity);
        }
    }

    pub(super) fn load(face: &Face, id: u32) -> Option<Self> {
        let gid = GlyphId::new(id);
        let font = face.font()?;
        let outlines = font.outline_glyphs();
        let outline = |g| {
            let mut path = Path(Vec::new());
            outlines
                .get(g)?
                .draw(
                    DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                    &mut path,
                )
                .ok()?;
            Some(path.0)
        };
        if let Ok(colr) = font.colr() {
            if let Some(range) = colr.v0_base_glyph(gid) {
                let palette = font.cpal().ok()?;
                let colours = palette.color_records_array()?.ok()?;
                let start = usize::from(palette.color_record_indices().first()?.get());
                let mut layers = Vec::new();
                for index in range {
                    let (g, n) = colr.v0_layer(index)?;
                    let c = colours.get(start + usize::from(n))?;
                    layers.push((
                        outline(g.into())?,
                        [c.red(), c.green(), c.blue(), c.alpha()],
                    ));
                }
                return Some(Self::Layers(layers));
            }
        }
        if let Some(pixels) = Bitmap::load(face, id) {
            return Some(Self::Pixels(pixels));
        }
        Some(Self::Mono(outline(gid)?))
    }

    pub(super) fn bounds(&self, matrix: Transform) -> Option<[f32; 4]> {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut cover = |p: Point| {
            let p = matrix.transform_point(p);
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        };
        match self {
            Self::Layers(layers) => {
                for (path, _) in layers {
                    for cmd in path {
                        match *cmd {
                            Command::MoveTo(p) | Command::LineTo(p) => cover(p),
                            Command::QuadTo(a, b) => [a, b].into_iter().for_each(&mut cover),
                            Command::CurveTo(a, b, c) => [a, b, c].into_iter().for_each(&mut cover),
                            Command::Close => {}
                        }
                    }
                }
            }
            Self::Pixels(image) => {
                for x in [0., image.width as f32] {
                    for y in [0., image.height as f32] {
                        cover(image.units.transform_point(Point::new(x, y)));
                    }
                }
            }
            Self::Mono(_) => return None,
        }
        (b[0] < b[2] && b[1] < b[3]).then_some(b)
    }

    pub(super) fn colour(
        &self,
        rgba: &mut [u8],
        dims: (u32, u32),
        matrix: Transform,
        opacity: f32,
    ) -> Option<[u32; 4]> {
        match self {
            Self::Layers(layers) => layers
                .iter()
                .filter_map(|(path, c)| {
                    super::paint(rgba, dims, path, matrix, Fill::NonZero, *c, opacity)
                })
                .reduce(|a, b| {
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[2].max(b[2]),
                        a[3].max(b[3]),
                    ]
                }),
            Self::Pixels(image) => image.draw(rgba, dims, matrix, opacity),
            Self::Mono(_) => None,
        }
    }
}

pub(super) struct Bitmap {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    units: Transform,
}

impl Bitmap {
    fn load(face: &Face, id: u32) -> Option<Self> {
        let font = face.bitmap_face()?;
        let image =
            font.glyph_raster_image(ttf_parser::GlyphId(u16::try_from(id).ok()?), u16::MAX)?;
        if image.format != ttf_parser::RasterImageFormat::PNG || image.pixels_per_em == 0 {
            return None;
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(image.data));
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().ok()?;
        let mut rgba = vec![
            0;
            reader
                .output_buffer_size()
                .filter(|n| *n <= 4 * 1024 * 1024)?
        ];
        let info = reader.next_frame(&mut rgba).ok()?;
        if info.color_type != png::ColorType::Rgba {
            return None;
        }
        let k = f32::from(font.units_per_em()) / f32::from(image.pixels_per_em);
        let units = Transform::new(
            k,
            0.,
            0.,
            -k,
            k * f32::from(image.x),
            k * (f32::from(image.y) + info.height as f32),
        );
        Some(Self {
            rgba,
            width: info.width,
            height: info.height,
            units,
        })
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn gather(&self, p: Point, share: f32, pixel: &mut [f32; 4]) {
        let (u, v) = ((p.x - 0.5).max(0.), (p.y - 0.5).max(0.));
        let (dx, dy) = (u.fract(), v.fract());
        for (j, wy) in [(v as u32, 1. - dy), (v as u32 + 1, dy)] {
            for (i, wx) in [(u as u32, 1. - dx), (u as u32 + 1, dx)] {
                let at =
                    ((j.min(self.height - 1) * self.width + i.min(self.width - 1)) * 4) as usize;
                let Some(c) = self.rgba.get(at..at + 4) else {
                    return;
                };
                let a = share * wx * wy * f32::from(c[3]);
                for k in 0..3 {
                    pixel[k] += a * f32::from(c[k]);
                }
                pixel[3] += a;
            }
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn draw(
        &self,
        dest: &mut [u8],
        (w, h): (u32, u32),
        matrix: Transform,
        opacity: f32,
    ) -> Option<[u32; 4]> {
        let map = super::columns::after(&self.units, &matrix);
        let inverse = super::columns::inverse(&map)?;
        let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
        for x in [0., self.width as f32] {
            for y in [0., self.height as f32] {
                let p = map.transform_point(Point::new(x, y));
                l = l.min(p.x as u32);
                t = t.min(p.y as u32);
                r = r.max(p.x.ceil() as u32).min(w);
                b = b.max(p.y.ceil() as u32).min(h);
            }
        }
        let across = |x: f32, y: f32| (x.hypot(y) - 0.01).ceil().clamp(1., 16.) as u32;
        let nx = across(inverse.xx, inverse.xy);
        let ny = across(inverse.yx, inverse.yy);
        let share = 1. / (nx * ny) as f32;
        for y in t..b {
            for x in l..r {
                let mut pixel = [0.; 4];
                for n in 0..nx * ny {
                    let p = inverse.transform_point(Point::new(
                        x as f32 + ((n % nx) as f32 + 0.5) / nx as f32,
                        y as f32 + ((n / nx) as f32 + 0.5) / ny as f32,
                    ));
                    if p.x >= 0. && p.y >= 0. && p.x < self.width as f32 && p.y < self.height as f32
                    {
                        self.gather(p, share, &mut pixel);
                    }
                }
                if pixel[3] > 0. {
                    let pos = ((y * w + x) * 4) as usize;
                    super::over(
                        dest.get_mut(pos..pos + 4)?,
                        [0, 1, 2].map(|k| (pixel[k] / pixel[3]).round() as u8),
                        opacity * pixel[3] / 255.,
                    );
                }
            }
        }
        Some([l, t, r, b])
    }
}
