//! Turning a layered image file into a composition.
//!
//! # In plain terms
//!
//! A Photoshop document comes in as a folder of footage items, one per layer,
//! and a composition the size of the document holding a Footage layer for
//! each. Every layer is read at the document's size, so each one sits where it
//! sat in Photoshop with a centred transform and nothing else. A solid colour
//! fill with no mask becomes a Solid layer instead, and a layer keeps the
//! layer styles that Lumit also has. A vector mask the file has not already
//! drawn into the layer's picture becomes masks on the layer. An adjustment
//! layer becomes an Adjustment layer carrying the nearest effect, switched on
//! where that gives Photoshop's picture and off where it does not.
//!
//! A group becomes a layer group where that changes nothing about the
//! picture: straight inside a composition, passing its layers' blend modes
//! through, at full opacity. Any other group becomes a composition of its own
//! and a Precomp layer, since layer groups do not nest and carry no opacity
//! or blend mode.
//!
//! An Illustrator document comes in the same way, with a Footage layer for
//! each of its top-level layers. Illustrator gives blend modes to objects,
//! not layers, so a layer whose objects are all in one mode takes that mode,
//! and a layer of objects in several modes comes in as a layer for each run
//! of one mode. Opacity is already in the pictures.
//!
//! Pure, like `edits`: it returns ops and commits nothing.

use std::path::Path;

use lumit_core::anim::Property;
use lumit_core::file_layer::FileLayer;
use lumit_core::group::LayerGroup;
use lumit_core::mask::{BezierPath, Mask, MaskMode, Vertex};
use lumit_core::model::{
    BlendMode, Composition, Document, EffectInstance, EffectValue, Folder, FootageItem, Layer,
    LayerInputSource, LayerKind, LinearColour, MatteChannel, MatteRef, MediaRef, MotionBlur,
    ProjectItem, SolidDef,
};
use lumit_core::ops::Op;
use lumit_core::time::{Duration, FrameRate, Rational};
use lumit_media::ai::AiDocument;
use lumit_media::psd::{PsdDocument, PsdLayer, Section};
use uuid::Uuid;

mod styles;

/// Lumit's blend mode for one of Photoshop's four-letter keys. Dissolve, and
/// any key newer than this table, comes in as Normal.
fn blend_of(key: [u8; 4]) -> BlendMode {
    match &key {
        b"dark" => BlendMode::Darken,
        b"mul " => BlendMode::Multiply,
        b"idiv" => BlendMode::ColourBurn,
        b"lbrn" => BlendMode::LinearBurn,
        b"dkCl" => BlendMode::DarkerColour,
        b"lddg" => BlendMode::Add,
        b"lite" => BlendMode::Lighten,
        b"scrn" => BlendMode::Screen,
        b"div " => BlendMode::ColourDodge,
        b"lgCl" => BlendMode::LighterColour,
        b"over" => BlendMode::Overlay,
        b"sLit" => BlendMode::SoftLight,
        b"hLit" => BlendMode::HardLight,
        b"lLit" => BlendMode::LinearLight,
        b"vLit" => BlendMode::VividLight,
        b"pLit" => BlendMode::PinLight,
        b"hMix" => BlendMode::HardMix,
        b"diff" => BlendMode::Difference,
        b"smud" => BlendMode::Exclusion,
        b"fsub" => BlendMode::Subtract,
        b"fdiv" => BlendMode::Divide,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Colour,
        b"lum " => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

/// An sRGB colour from 0 to 255 as the linear one Lumit keeps.
fn linear(colour: [f64; 3]) -> [f32; 3] {
    colour.map(|c| lumit_core::pixels::srgb_decode(c.round() as u8))
}

/// A Lab colour as Photoshop writes one, under D50 light, as scene-linear
/// sRGB. A colour sRGB can't hold is cut to the nearest it can.
fn lab_to_linear(l: f64, a: f64, b: f64) -> [f32; 3] {
    let fy = (l + 16.0) / 116.0;
    let unbend = |f: f64| {
        if f > 6.0 / 29.0 {
            f * f * f
        } else {
            3.0 * (6.0_f64 / 29.0).powi(2) * (f - 4.0 / 29.0)
        }
    };
    let (x, y, z) = (
        0.964_22 * unbend(fy + a / 500.0),
        unbend(fy),
        0.825_21 * unbend(fy - b / 200.0),
    );
    // From D50 to sRGB's own white and primaries, in one matrix.
    [
        3.133_856_1 * x - 1.616_866_7 * y - 0.490_614_6 * z,
        -0.978_768_4 * x + 1.916_141_5 * y + 0.033_454 * z,
        0.071_945_3 * x - 0.228_991_4 * y + 1.405_242_7 * z,
    ]
    .map(|c| c.clamp(0.0, 1.0) as f32)
}

fn masks(psd: &PsdDocument, record: &PsdLayer) -> Vec<Mask> {
    let Some(vector) = record.vector_mask() else {
        return Vec::new();
    };
    let place = |(x, y): (f64, f64)| (x * f64::from(psd.width), y * f64::from(psd.height));
    let dense = vector.density < 255 && vector.paths.len() == 1;
    let opacity = if dense {
        f64::from(vector.density) / 2.55
    } else {
        100.0
    };
    let subpaths = vector.paths.iter().enumerate();
    subpaths
        .map(|(index, subpath)| {
            let vertices = subpath.knots.iter().map(|[before, point, after]| {
                let (pos, before, after) = (place(*point), place(*before), place(*after));
                Vertex {
                    pos,
                    tan_in: (before.0 - pos.0, before.1 - pos.1),
                    tan_out: (after.0 - pos.0, after.1 - pos.1),
                }
            });
            // The first subpath is the shape itself, unless it is cut out of
            // the whole layer.
            let mode = match (index, subpath.operation) {
                (_, 2) => MaskMode::Subtract,
                (0, _) => MaskMode::Add,
                (_, 3) => MaskMode::Intersect,
                (_, 0) => MaskMode::Difference,
                _ => MaskMode::Add,
            };
            // An inverted mask is the same list with every step turned over.
            let (mode, inverted) = match mode {
                _ if dense => (
                    MaskMode::Subtract,
                    (mode != MaskMode::Subtract) != vector.inverted,
                ),
                _ if !vector.inverted => (mode, false),
                MaskMode::Add => (MaskMode::Intersect, true),
                MaskMode::Intersect => (MaskMode::Add, true),
                MaskMode::Subtract => (MaskMode::Add, false),
                _ => (mode, false),
            };
            Mask {
                id: Uuid::now_v7(),
                name: record.name.clone(),
                path: BezierPath {
                    vertices: vertices.collect(),
                    closed: true,
                },
                path_keys: Vec::new(),
                inverted,
                opacity: Property::fixed(opacity),
                mode,
                feather: Property::fixed(vector.feather * 2.0),
                vertex_feather: Vec::new(),
                expansion: Property::zero(),
                extra: serde_json::Map::new(),
            }
        })
        .collect()
}

fn adjustment(record: &PsdLayer) -> Option<(Vec<EffectInstance>, bool)> {
    let word = |path: &str| record.number(path);
    let colour = |[r, g, b]: [f32; 3]| {
        EffectValue::Colour([r, g, b, 1.0].map(|c| Property::fixed(f64::from(c))))
    };
    let mut rows: Vec<(String, f64)> = Vec::new();
    let mut others: Vec<(&str, EffectValue)> = Vec::new();
    let mut second = None;
    let mut same = false;
    let (vibrance, saturation) = (word("vibA/vibrance"), word("vibA/Strt"));
    let name = if word("nvrt").is_some() {
        same = true;
        "invert"
    } else if let Some(levels) = word("post/0") {
        rows.push(("levels".into(), levels));
        "posterize"
    } else if let Some(level) = word("thrs/0") {
        // Photoshop counts the level from 0 to 255 and Lumit in per cent.
        rows.push(("level".into(), level * 100.0 / 255.0));
        "threshold"
    } else if word("brit").is_some() {
        // A newer Photoshop keeps the real numbers in a block beside the old
        // one, and leaves the old one at zero.
        rows.push(("brightness".into(), word("CgEd/Brgh").or(word("brit/0"))?));
        rows.push(("contrast".into(), word("CgEd/Cntr").or(word("brit/1"))?));
        "brightness"
    } else if let Some(stops) = word("expA/0") {
        rows.push(("stops".into(), stops));
        same = word("expA/1") == Some(0.0) && word("expA/2") == Some(1.0);
        "exposure"
    } else if word("hue2/0") == Some(2.0) {
        // Colourise throws the picture's own hue away, which no row here does.
        if word("hue2/1") != Some(0.0) {
            return None;
        }
        let ranges = [
            "master", "reds", "yellows", "greens", "cyans", "blues", "magentas",
        ];
        for (place, range) in ranges.into_iter().enumerate() {
            // Master's three numbers start at the sixth. Each range is seven
            // numbers: its four edges, then its three.
            let at = 5 + place * 7;
            for (i, row) in ["hue", "saturation", "lightness"].into_iter().enumerate() {
                rows.push((format!("{range}_{row}"), word(&format!("hue2/{}", at + i))?));
            }
        }
        same = rows
            .iter()
            .all(|(id, value)| *value == 0.0 || id == "master_hue" || id == "master_lightness");
        "hue_saturation"
    } else if word("levl/0") == Some(2.0) {
        // Five numbers a channel: the four levels from 0 to 255, then gamma
        // in hundredths.
        let levels = [
            ("in_black", 255.0),
            ("in_white", 255.0),
            ("out_black", 255.0),
            ("out_white", 255.0),
            ("gamma", 100.0),
        ];
        for (place, channel) in ["master", "red", "green", "blue"].into_iter().enumerate() {
            for (i, (row, full)) in levels.into_iter().enumerate() {
                let stored = word(&format!("levl/{}", 1 + place * 5 + i))?;
                rows.push((format!("{channel}_{row}"), stored / full));
            }
        }
        // Photoshop stops a value at the output white, and Lumit lets one past
        // the input white carry on.
        same = rows
            .iter()
            .all(|(id, value)| !id.ends_with("out_white") || *value == 1.0);
        "levels"
    } else if word("curv/0") == Some(1.0) {
        // A bit for each curve that is there: composite, red, green, blue.
        // Each is a count and that many points from 0 to 255, the output
        // before the input.
        let there = word("curv/2")? as u32;
        let mut at = 3;
        for (bit, channel) in ["master", "red", "green", "blue"].into_iter().enumerate() {
            if there & (1 << bit) == 0 {
                continue;
            }
            // Photoshop's curve holds up to nineteen points and Lumit's
            // sixteen.
            let count = word(&format!("curv/{at}"))? as usize;
            if !(2..=lumit_core::fx::params::CURVE_MAX_POINTS).contains(&count) {
                return None;
            }
            let mut points = Vec::new();
            for i in (at + 1..).step_by(2).take(count) {
                let point = [
                    word(&format!("curv/{}", i + 1))?,
                    word(&format!("curv/{i}"))?,
                ];
                if point.iter().any(|v| !(0.0..=255.0).contains(v)) {
                    return None;
                }
                points.push(point.map(|v| (v / 255.0) as f32));
            }
            at += 1 + count * 2;
            others.push((channel, EffectValue::Curve(points)));
        }
        same = true;
        "curves"
    } else if word("blwh/Rd  ").is_some() {
        let weights = [
            ("reds", "Rd  "),
            ("yellows", "Yllw"),
            ("greens", "Grn "),
            ("cyans", "Cyn "),
            ("blues", "Bl  "),
            ("magentas", "Mgnt"),
        ];
        for (row, key) in weights {
            rows.push((row.into(), word(&format!("blwh/{key}"))?));
        }
        let tint = word("blwh/useTint") == Some(1.0);
        others.push(("tint", EffectValue::Bool(tint)));
        match ["Rd  ", "Grn ", "Bl  "].map(|key| word(&format!("blwh/tintColor/{key}"))) {
            [Some(red), Some(green), Some(blue)] => {
                others.push(("tint_colour", colour(linear([red, green, blue]))));
            }
            // A tint whose colour is not red, green and blue is not read.
            _ if tint => return None,
            _ => {}
        }
        same = !tint;
        "black_and_white"
    } else if vibrance.is_some() || saturation.is_some() {
        // Vibrancy only lifts, so a negative Vibrance has no row to land on.
        let vibrance = vibrance.unwrap_or(0.0);
        if vibrance < 0.0 {
            return None;
        }
        rows.push(("amount".into(), vibrance));
        // Photoshop counts Saturation from no change and Lumit from 100.
        if let Some(saturation) = saturation.filter(|s| *s != 0.0) {
            rows.push(("saturation".into(), 100.0 + saturation));
            second = Some("saturation");
        }
        "vibrancy"
    } else if word("blnc").is_some() {
        // Three numbers each for shadows, midtones and highlights, from -100
        // to 100, towards red, green and blue. Lumit grades with lift, gamma
        // and gain, so a full slider is taken as a tenth of lift, or a stop of
        // gamma or gain.
        for (place, row) in ["lift", "gamma", "gain"].into_iter().enumerate() {
            let mut rgb = [0.0; 3];
            for (i, channel) in rgb.iter_mut().enumerate() {
                let slider = word(&format!("blnc/{}", place * 3 + i))?;
                if !(-100.0..=100.0).contains(&slider) {
                    return None;
                }
                *channel = match row {
                    "lift" => slider / 1000.0,
                    _ => (slider / 100.0).exp2(),
                } as f32;
            }
            others.push((row, colour(rgb)));
        }
        "colour_balance"
    } else if word("phfl").is_some() {
        // A version, the glass's colour, the density in per cent as two
        // words, and a byte for Preserve luminosity. Only the older layout
        // says how its colour is written, as a colour space and four numbers,
        // and Photoshop's own filters are in Lab there. The newer layout is
        // three numbers with no scale written down anywhere, so it is left
        // out.
        let part = |i: usize| word(&format!("phfl/{i}"));
        if part(0)? != 2.0 || part(1)? != 7.0 {
            return None;
        }
        let density = part(6)? * 65536.0 + part(7)?.rem_euclid(65536.0);
        if !(0.0..=100.0).contains(&density) {
            return None;
        }
        rows.push(("density".into(), density));
        let glass = lab_to_linear(part(2)? / 100.0, part(3)? / 100.0, part(4)? / 100.0);
        others.push(("colour", colour(glass)));
        others.push((
            "filter",
            EffectValue::Choice(lumit_core::fx::effects::photo_filter::PhotoFilter::CUSTOM),
        ));
        // The byte is the top half of a ninth word. A block too short to hold
        // it keeps Photoshop's default, which is on.
        let keep = part(8).is_none_or(|byte| byte != 0.0);
        others.push(("preserve_luminosity", EffectValue::Bool(keep)));
        "photo_filter"
    } else {
        return None;
    };
    let mut effects = vec![lumit_core::fx::builtins::instantiate(name)?];
    if let Some(second) = second {
        effects.push(lumit_core::fx::builtins::instantiate(second)?);
    }
    let rows = rows
        .into_iter()
        .map(|(id, value)| (id, EffectValue::Float(Property::fixed(value))))
        .chain(others.into_iter().map(|(id, value)| (id.to_owned(), value)));
    for (id, value) in rows {
        let mut params = effects.iter_mut().flat_map(|e| &mut e.params);
        if let Some(param) = params.find(|p| p.id == id) {
            param.value = value;
        }
    }
    // Lumit lays an adjustment over the picture in linear light and leaves
    // its blend mode out, and Photoshop fades it in the encoded picture. So a
    // grade between two sRGB curves takes the layer's opacity as its Mix, and
    // exposure only gives Photoshop's picture at full opacity.
    let encoded = name != "exposure";
    let full = record.opacity == 255 && record.fill_opacity == 255;
    let same = same && record.blend == *b"norm" && (encoded || full);
    if same && encoded {
        let opacity = f64::from(record.opacity) * f64::from(record.fill_opacity) / 650.25;
        for param in effects.iter_mut().flat_map(|e| &mut e.params) {
            if param.id == "mix" {
                param.value = EffectValue::Float(Property::fixed(opacity));
            }
        }
        let curve = |direction: u32| {
            let mut curve = lumit_core::fx::builtins::instantiate("srgb_curve")?;
            let param = curve.params.iter_mut().find(|p| p.id == "direction")?;
            param.value = EffectValue::Choice(direction);
            Some(curve)
        };
        effects.insert(0, curve(0)?);
        effects.push(curve(1)?);
    }
    Some((effects, same))
}

pub(crate) enum Layered {
    Psd(PsdDocument),
    /// An Illustrator document, how it is to come in, and for
    /// **Import as ▸ Shapes** its shape art, read beforehand.
    Ai(AiDocument, crate::api::project::BridgeAiImport, AiShapes),
}

impl Layered {
    /// `None` unless `path` is a layered file of a kind that is read, holding
    /// two or more layers with a picture. An Illustrator document is read as
    /// `how` says: one of a single layer still comes in as a composition when
    /// it is cut along its sublayers or made into shapes.
    pub(crate) fn open(path: &Path, how: crate::api::project::BridgeAiImport) -> Option<Self> {
        use crate::api::project::BridgeAiImport;
        if lumit_media::psd::is_psd(path) {
            let psd = lumit_media::psd::open(path).ok()?;
            let pictures = psd.layers.iter().filter(|l| l.has_pixels()).count();
            return (pictures >= 2).then_some(Self::Psd(psd));
        }
        if lumit_media::ai::is_ai(path) {
            let ai = match how {
                BridgeAiImport::Layers => lumit_media::ai::open(path),
                BridgeAiImport::LayersAndSublayers => lumit_media::ai::open_sublayers(path, false),
                _ => lumit_media::ai::open_sublayers(path, true),
            }
            .ok()?;
            let enough = match how {
                BridgeAiImport::Layers => ai.layers.len() >= 2,
                BridgeAiImport::LayersAndSublayers | BridgeAiImport::LayersSublayersAndGroups => {
                    ai.layers.len() >= 2 || ai.layers.iter().any(|l| !l.pieces.is_empty())
                }
                BridgeAiImport::Shapes => !ai.layers.is_empty(),
            };
            if !enough {
                return None;
            }
            let mut shapes = AiShapes::new();
            if how == BridgeAiImport::Shapes {
                for index in 0..ai.layers.len() {
                    let place = u32::try_from(index).ok();
                    let objects = Some(lumit_media::ai::OBJECTS);
                    let Ok(paths) = lumit_media::ai::read_paths(path, place, objects) else {
                        continue;
                    };
                    shapes.insert(index, paths);
                }
            }
            return Some(Self::Ai(ai, how, shapes));
        }
        None
    }

    /// The document's size in pixels.
    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Self::Psd(psd) => (psd.width, psd.height),
            Self::Ai(ai, ..) => (ai.width, ai.height),
        }
    }

    /// The ops that fill `comp` with the file's layers, and how many layers
    /// were left out because they hold no picture.
    ///
    /// `comp` is new and empty. `comp_size`, `rate` and `out` are its size,
    /// frame rate and length, and `first_index` is where the next project
    /// item goes.
    pub(crate) fn ops(
        &self,
        path: &Path,
        comp: Uuid,
        comp_size: (u32, u32),
        rate: FrameRate,
        out: Rational,
        first_index: usize,
    ) -> (Vec<Op>, u32) {
        match self {
            Self::Psd(psd) => psd_ops(psd, path, comp, comp_size, rate, out, first_index),
            Self::Ai(ai, how, shapes) => (
                ai_ops(
                    ai,
                    *how,
                    shapes,
                    path,
                    comp,
                    comp_size,
                    rate,
                    out,
                    first_index,
                ),
                0,
            ),
        }
    }
}

pub(crate) fn remember_ids(doc: &mut Document) {
    let mut read = std::collections::HashMap::new();
    for item in doc.items.iter_mut() {
        let ProjectItem::Footage(f) = item else {
            continue;
        };
        let path = Path::new(&f.media.absolute_path);
        let Some(layer) = f.source_layer.as_mut().filter(|l| l.id.is_none()) else {
            continue;
        };
        if !lumit_media::psd::is_psd(path) {
            continue;
        }
        let psd = read
            .entry(path.to_path_buf())
            .or_insert_with(|| lumit_media::psd::open(path).ok());
        layer.id = psd
            .as_ref()
            .and_then(|psd| psd.layers.get(layer.place as usize)?.id());
    }
}

fn layer_item(
    path: &Path,
    id: Uuid,
    index: usize,
    name: &str,
    file_id: Option<u32>,
) -> ProjectItem {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    ProjectItem::Footage(FootageItem {
        id,
        name: format!("{name}/{file_name}"),
        media: MediaRef {
            relative_path: file_name,
            absolute_path: path.to_string_lossy().into_owned(),
            // Stamped now, as an imported file's is. Every layer of one
            // file has the same one, so a shared project sends the file
            // once for all of them.
            fingerprint: lumit_project::fingerprint_path(path).ok(),
            extra: serde_json::Map::new(),
        },
        colour_space: None,
        sequence: None,
        source_layer: u32::try_from(index)
            .ok()
            .map(|place| FileLayer { place, id: file_id }),
        interpretation: Default::default(),
        extra: serde_json::Map::new(),
    })
}

fn filed(
    path: &Path,
    items: Vec<ProjectItem>,
    layers: Vec<Layer>,
    groups: Vec<LayerGroup>,
    comp: Uuid,
    first_index: usize,
) -> Vec<Op> {
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut ops = Vec::new();
    let folder = Uuid::now_v7();
    let children: Vec<Uuid> = items.iter().map(ProjectItem::id).collect();
    for (at, item) in items.into_iter().enumerate() {
        ops.push(Op::AddItem {
            index: first_index + at,
            item: Box::new(item),
        });
    }
    ops.push(Op::AddItem {
        index: first_index + children.len(),
        item: Box::new(ProjectItem::Folder(Folder {
            id: folder,
            name: format!("{stem} layers"),
            children: Vec::new(),
            extra: serde_json::Map::new(),
        })),
    });
    ops.push(Op::SetFolderChildren { folder, children });
    for (index, layer) in layers.into_iter().enumerate() {
        ops.push(Op::AddLayer {
            comp,
            index,
            layer: Box::new(layer),
        });
    }
    for (index, group) in groups.into_iter().enumerate() {
        ops.push(Op::GroupLayers {
            comp,
            index,
            group: Box::new(group),
        });
    }
    ops
}

/// The paths of each top-level layer of an Illustrator document, each told
/// what holds it, for **Import as ▸ Shapes**, keyed by the layer's place.
pub(crate) type AiShapes = std::collections::HashMap<usize, Vec<lumit_media::ai::paths::AiPath>>;

/// What one layer of an Illustrator document comes in as: the runs or
/// pieces to read, bottom first, each with the run [`lumit_media::ai::read_layer`]
/// takes, its name and blend mode.
fn ai_units(record: &lumit_media::ai::AiLayer) -> Vec<(Option<u32>, String, BlendMode)> {
    // A layer of objects in more than one blend mode comes in as a layer for
    // each run of one mode, numbered from the bottom, so each blends with
    // what is under it as it does in Illustrator.
    if record.blends.len() < 2 {
        let blend = record
            .blends
            .first()
            .map_or(BlendMode::Normal, |b| ai_blend(b));
        return vec![(None, record.name.clone(), blend)];
    }
    record
        .blends
        .iter()
        .enumerate()
        .map(|(run, blend)| {
            let name = format!("{} {}", record.name, run + 1);
            (u32::try_from(run).ok(), name, ai_blend(blend))
        })
        .collect()
}

/// Builds the layers of an Illustrator document, one composition at a time.
struct AiBuild<'a> {
    path: &'a Path,
    size: (u32, u32),
    comp_size: (u32, u32),
    rate: FrameRate,
    out: Rational,
    items: Vec<ProjectItem>,
    /// The run number of a piece, as the document was cut: down to its
    /// groups, or along its sublayers only.
    piece: fn(u32) -> u32,
}

impl AiBuild<'_> {
    /// One run or piece of layer `index` as a Footage layer of the file.
    fn unit(
        &mut self,
        index: usize,
        run: Option<u32>,
        name: String,
        blend: BlendMode,
        within: (u32, u32),
        bounds: Option<[u32; 4]>,
    ) -> Option<Layer> {
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let mut transform = crate::edits::centred_transform(width, height, within.0, within.1);
        // A piece is read on a frame only as big as its box, so the anchor
        // moves by the box's corner for it to sit where it was.
        if let Some([left, top, ..]) = bounds {
            transform.anchor_x = Property::fixed(width * 0.5 - f64::from(left));
            transform.anchor_y = Property::fixed(height * 0.5 - f64::from(top));
        }
        let id = Uuid::now_v7();
        self.items
            .push(layer_item(self.path, id, index, &name, run));
        let mut layer =
            crate::edits::base_layer(name, LayerKind::Footage { item: id }, self.out, transform);
        layer.blend = blend;
        Some(layer)
    }

    /// One path as a Shape layer. `None` for one with nothing to draw.
    fn shape(
        &self,
        name: String,
        path: &lumit_media::ai::paths::AiPath,
        within: (u32, u32),
    ) -> Option<Layer> {
        let contents = crate::outlines::vector_art(vec![path.clone()]);
        if contents.is_empty() {
            return None;
        }
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let transform = crate::edits::centred_transform(width, height, within.0, within.1);
        let bounds = lumit_core::shape::contents_bounds(&contents, 0.0);
        let mut layer =
            crate::edits::base_layer(name, LayerKind::Shape { contents }, self.out, transform);
        // A shape layer's art is measured from the corner of its box, so the
        // anchor moves by that corner for the art to sit where it was.
        if let Some((x0, y0, ..)) = bounds {
            crate::api::assets::shift_property(&mut layer.transform.anchor_x, -x0);
            crate::api::assets::shift_property(&mut layer.transform.anchor_y, -y0);
        }
        layer.blend = ai_blend(&path.blend);
        Some(layer)
    }

    /// The layers, bottom first, of `members`, paths of layer `record` all
    /// inside sublayer or group `inside` (`None` for the top-level layer
    /// itself): a Shape layer for each path of its own, and a composition for
    /// each layer or group straight inside it.
    fn objects(
        &mut self,
        record: &lumit_media::ai::AiLayer,
        paths: &[lumit_media::ai::paths::AiPath],
        inside: Option<u32>,
        members: &[usize],
        within: (u32, u32),
    ) -> Vec<Layer> {
        use lumit_media::ai::AiKind;
        let sub = |at: u32| record.sublayers.get(at as usize);
        // The layer or group straight inside `inside` that holds `path`, or
        // `None` for a path of `inside`'s own.
        let child = |path: usize| {
            let mut at = paths.get(path)?.owner?;
            loop {
                if Some(at) == inside {
                    return None;
                }
                let parent = sub(at)?.parent;
                if parent == inside {
                    return Some(at);
                }
                at = parent?;
            }
        };
        let mut blocks: Vec<(Option<u32>, Vec<usize>)> = Vec::new();
        for &path in members {
            let holder = child(path);
            match blocks.last_mut() {
                Some((last, list)) if *last == holder => list.push(path),
                _ => blocks.push((holder, vec![path])),
            }
        }
        let (mut shapes, mut groups) = (0, 0);
        let mut out = Vec::new();
        for (holder, list) in blocks {
            let Some(at) = holder else {
                for path in list {
                    shapes += 1;
                    let one = paths.get(path).filter(|p| p.contours.len() > 1);
                    let name = match one {
                        Some(_) => format!("Compound path {shapes}"),
                        None => format!("Path {shapes}"),
                    };
                    if let Some(layer) = paths.get(path).and_then(|p| self.shape(name, p, within)) {
                        out.push(layer);
                    }
                }
                continue;
            };
            let Some(holder) = sub(at) else {
                continue;
            };
            let size = self.comp_size;
            let layers = self.objects(record, paths, Some(at), &list, size);
            if layers.is_empty() {
                continue;
            }
            let name = match holder.kind {
                AiKind::Layer => holder.name.clone(),
                AiKind::Group => {
                    groups += 1;
                    format!("Group {groups}")
                }
                AiKind::ClipGroup => {
                    groups += 1;
                    format!("Clip group {groups}")
                }
                AiKind::LivePaint => {
                    groups += 1;
                    format!("Live Paint {groups}")
                }
            };
            let mut layer = self.comp(&name, layers, within);
            layer.switches.visible = holder.visible;
            out.push(layer);
        }
        out
    }

    /// A composition the document's size holding `layers`, given bottom
    /// first, and a Precomp layer of it that lets its layers blend with what
    /// is under it, as a layer of Illustrator's does.
    fn comp(&mut self, name: &str, mut layers: Vec<Layer>, within: (u32, u32)) -> Layer {
        layers.reverse();
        let inner = Composition {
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
            name: name.to_owned(),
            width: self.comp_size.0,
            height: self.comp_size.1,
            frame_rate: self.rate,
            duration: Duration(self.out),
            background: LinearColour::BLACK,
            work_area: None,
            layers,
            markers: Vec::new(),
            motion_blur: MotionBlur::default(),
            extra: serde_json::Map::new(),
        };
        let (width, height) = (f64::from(self.comp_size.0), f64::from(self.comp_size.1));
        let mut layer = crate::edits::base_layer(
            name.to_owned(),
            LayerKind::Precomp { comp: inner.id },
            self.out,
            crate::edits::centred_transform(width, height, within.0, within.1),
        );
        layer.switches.collapse = true;
        self.items.push(ProjectItem::Composition(inner.into()));
        layer
    }

    /// The layers, bottom first, of the pieces `list` of layer `index`, all
    /// inside sublayer `inside` (`None` for the top-level layer itself), whose
    /// own pieces are named `name`.
    fn pieces(
        &mut self,
        index: usize,
        record: &lumit_media::ai::AiLayer,
        inside: Option<u32>,
        name: &str,
        list: &[usize],
        within: (u32, u32),
    ) -> Vec<Layer> {
        let sub = |at: u32| record.sublayers.get(at as usize);
        // The sublayer straight inside `inside` that holds `piece`, or `None`
        // for a piece of `inside`'s own.
        let child = |piece: usize| {
            let mut at = record.pieces.get(piece)?.sublayer?;
            loop {
                if Some(at) == inside {
                    return None;
                }
                let parent = sub(at)?.parent;
                if parent == inside {
                    return Some(at);
                }
                at = parent?;
            }
        };
        // Consecutive pieces held by one sublayer go together.
        let mut blocks: Vec<(Option<u32>, Vec<usize>)> = Vec::new();
        for &piece in list {
            let holder = child(piece);
            match blocks.last_mut() {
                Some((last, members)) if *last == holder => members.push(piece),
                _ => blocks.push((holder, vec![piece])),
            }
        }
        let mut out = Vec::new();
        let mut groups = 0;
        for (holder, members) in blocks {
            let Some(at) = holder else {
                out.extend(self.named(index, record, name, &members, true, within));
                continue;
            };
            let Some(sublayer) = sub(at) else {
                continue;
            };
            // A sublayer some of whose pieces belong to its groups or to its
            // own sublayers becomes a composition of them.
            // So does a Live Paint group of several things painted, each a
            // path of its own.
            let live_paint = sublayer.kind == lumit_media::ai::AiKind::LivePaint;
            let nests = members
                .iter()
                .any(|&p| record.pieces.get(p).is_some_and(|p| p.sublayer != Some(at)))
                || (live_paint && members.len() > 1);
            // A group is named by its kind, numbered in drawing order among
            // the groups beside it, as Shapes names them.
            let name = {
                use lumit_media::ai::AiKind;
                match sublayer.kind {
                    AiKind::Layer => sublayer.name.clone(),
                    kind => {
                        groups += 1;
                        match kind {
                            AiKind::ClipGroup => format!("Clip group {groups}"),
                            AiKind::LivePaint => format!("Live Paint {groups}"),
                            _ => format!("Group {groups}"),
                        }
                    }
                }
            };
            if nests {
                let size = self.comp_size;
                let own = if live_paint { "Path" } else { name.as_str() };
                let layers = self.pieces(index, record, Some(at), own, &members, size);
                if layers.is_empty() {
                    continue;
                }
                let mut layer = self.comp(&name, layers, within);
                layer.switches.visible = sublayer.visible;
                out.push(layer);
            } else {
                let visible = sublayer.visible;
                out.extend(self.named(index, record, &name, &members, visible, within));
            }
        }
        out
    }

    /// `members`, pieces of layer `index`, as layers named `name`, numbered
    /// when there are several.
    fn named(
        &mut self,
        index: usize,
        record: &lumit_media::ai::AiLayer,
        name: &str,
        members: &[usize],
        visible: bool,
        within: (u32, u32),
    ) -> Vec<Layer> {
        let mut out = Vec::new();
        for (n, &piece) in members.iter().enumerate() {
            let Some((blend, bounds)) = record
                .pieces
                .get(piece)
                .map(|p| (ai_blend(&p.blend), p.bounds))
            else {
                continue;
            };
            let name = if members.len() > 1 {
                format!("{name} {}", n + 1)
            } else {
                name.to_owned()
            };
            let run = u32::try_from(piece).ok().map(self.piece);
            if let Some(mut layer) = self.unit(index, run, name, blend, within, bounds) {
                layer.switches.visible = visible;
                out.push(layer);
            }
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn ai_ops(
    ai: &AiDocument,
    how: crate::api::project::BridgeAiImport,
    shapes: &AiShapes,
    path: &Path,
    comp: Uuid,
    comp_size: (u32, u32),
    rate: FrameRate,
    out: Rational,
    first_index: usize,
) -> Vec<Op> {
    let mut build = AiBuild {
        path,
        size: (ai.width, ai.height),
        comp_size,
        rate,
        out,
        items: Vec::new(),
        piece: if how == crate::api::project::BridgeAiImport::LayersAndSublayers {
            lumit_media::ai::sublayer_piece
        } else {
            lumit_media::ai::piece
        },
    };
    let mut layers = Vec::new();
    for (index, record) in ai.layers.iter().enumerate() {
        if how == crate::api::project::BridgeAiImport::Shapes {
            // A top-level layer becomes a composition of a Shape layer for
            // each path, and of a composition for each layer and group in it.
            let Some(paths) = shapes.get(&index).filter(|p| !p.is_empty()) else {
                continue;
            };
            let all: Vec<usize> = (0..paths.len()).collect();
            let inner = build.objects(record, paths, None, &all, comp_size);
            if inner.is_empty() {
                continue;
            }
            let mut layer = build.comp(&record.name, inner, comp_size);
            layer.switches.visible = record.visible;
            layers.push(layer);
            continue;
        }
        let cut = how != crate::api::project::BridgeAiImport::Layers && !record.pieces.is_empty();
        if cut {
            // A top-level layer cut along its sublayers becomes a
            // composition of them.
            let all: Vec<usize> = (0..record.pieces.len()).collect();
            let inner = build.pieces(index, record, None, &record.name, &all, comp_size);
            if inner.is_empty() {
                continue;
            }
            let mut layer = build.comp(&record.name, inner, comp_size);
            layer.switches.visible = record.visible;
            layers.push(layer);
            continue;
        }
        for (run, name, blend) in ai_units(record) {
            if let Some(mut layer) = build.unit(index, run, name, blend, comp_size, None) {
                layer.switches.visible = record.visible;
                layers.push(layer);
            }
        }
    }
    // The file lists its layers bottom first, and a comp lists them top first.
    layers.reverse();
    filed(path, build.items, layers, Vec::new(), comp, first_index)
}

/// Lumit's blend mode for the one a PDF names. A mode Lumit doesn't have comes
/// in as Normal.
fn ai_blend(name: &str) -> BlendMode {
    match name {
        "Multiply" => BlendMode::Multiply,
        "Screen" => BlendMode::Screen,
        "Overlay" => BlendMode::Overlay,
        "Darken" => BlendMode::Darken,
        "Lighten" => BlendMode::Lighten,
        "ColorDodge" => BlendMode::ColourDodge,
        "ColorBurn" => BlendMode::ColourBurn,
        "HardLight" => BlendMode::HardLight,
        "SoftLight" => BlendMode::SoftLight,
        "Difference" => BlendMode::Difference,
        "Exclusion" => BlendMode::Exclusion,
        "Hue" => BlendMode::Hue,
        "Saturation" => BlendMode::Saturation,
        "Color" => BlendMode::Colour,
        "Luminosity" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

struct Scope<'a> {
    /// The group's header. `None` for the document.
    header: Option<&'a PsdLayer>,
    layers: Vec<Layer>,
    groups: Vec<LayerGroup>,
    /// The layer group being filled, and whether Photoshop had it switched on.
    fold: Option<(LayerGroup, bool)>,
    index: usize,
    clip: Option<usize>,
    styles: Vec<EffectInstance>,
    masks: Vec<Mask>,
    matte: Option<(ProjectItem, Layer)>,
    waiting: Vec<(Uuid, usize)>,
}

impl<'a> Scope<'a> {
    fn new(header: Option<&'a PsdLayer>) -> Self {
        Self {
            header,
            layers: Vec::new(),
            groups: Vec::new(),
            fold: None,
            index: 0,
            clip: None,
            styles: Vec::new(),
            masks: Vec::new(),
            matte: None,
            waiting: Vec::new(),
        }
    }

    fn place(&mut self, mut layer: Layer) {
        if let Some((group, visible)) = &mut self.fold {
            group.members.push(layer.id);
            layer.switches.visible &= *visible;
        }
        self.layers.push(layer);
    }

    fn place_at(&mut self, layer: Layer, index: usize, clip: Option<usize>) {
        if let Some(base) = clip.filter(|_| layer.matte.is_none()) {
            self.waiting.push((layer.id, base));
        }
        let matte = alpha_matte(layer.id, LayerInputSource::Masks);
        for (clipped, _) in self.waiting.iter().filter(|(_, base)| *base == index) {
            if let Some(above) = self.layers.iter_mut().find(|l| l.id == *clipped) {
                above.matte = Some(matte);
            }
        }
        self.place(layer);
    }
}

fn alpha_matte(layer: Uuid, source: LayerInputSource) -> MatteRef {
    MatteRef {
        layer,
        channel: MatteChannel::Alpha,
        inverted: false,
        source,
    }
}

fn clips(psd: &PsdDocument) -> Vec<Option<usize>> {
    let mut clips = vec![None; psd.layers.len()];
    let mut levels = vec![(None, false)];
    for (index, record) in psd.layers.iter().enumerate() {
        match record.section {
            Section::GroupEnd => {
                levels.push((None, false));
                continue;
            }
            Section::Group if levels.len() > 1 => {
                levels.pop();
            }
            _ => {}
        }
        let Some((base, plain)) = levels.last_mut() else {
            continue;
        };
        let layer = record.section == Section::Layer;
        if !record.clipped {
            (*base, *plain) = (Some(index), layer);
        } else if !(layer && *plain) {
            if let Some(clip) = clips.get_mut(index) {
                *clip = *base;
            }
            *plain = false;
        }
    }
    clips
}

/// How many groups may sit inside each other and each still become a
/// composition of its own. A group past that is read as plain layers of the
/// one it is in. Every composition inside another is a level the renderer
/// walks down by calling itself, and a file can hold thousands of groups.
const MAX_GROUP_DEPTH: usize = 16;

fn psd_ops(
    psd: &PsdDocument,
    path: &Path,
    comp: Uuid,
    comp_size: (u32, u32),
    rate: FrameRate,
    out: Rational,
    first_index: usize,
) -> (Vec<Op>, u32) {
    let footage = |id: Uuid, index: usize, record: &PsdLayer| {
        layer_item(path, id, index, &record.name, record.id())
    };
    let centred = |width: u32, height: u32| {
        let (width, height) = (f64::from(width), f64::from(height));
        crate::edits::centred_transform(width, height, comp_size.0, comp_size.1)
    };

    let hidden = |index: usize, record: &PsdLayer| {
        let id = Uuid::now_v7();
        let mut matte = crate::edits::base_layer(
            record.name.clone(),
            LayerKind::Footage { item: id },
            out,
            centred(psd.width, psd.height),
        );
        matte.switches.visible = false;
        (footage(id, index, record), matte)
    };

    let clips = clips(psd);
    let mut bases = vec![false; clips.len()];
    for base in clips.iter().flatten() {
        if let Some(base) = bases.get_mut(*base) {
            *base = true;
        }
    }
    let mut items = Vec::new();
    let mut scopes = vec![Scope::new(None)];
    let mut left_out = 0u32;
    let mut flat = 0u32;

    // The file lists its layers bottom first, and a comp lists them top first.
    for (index, record) in psd.layers.iter().enumerate().rev() {
        let depth = scopes.len();
        let clip = clips.get(index).copied().flatten();
        let Some(scope) = scopes.last_mut() else {
            break;
        };
        match record.section {
            // A layer group never changes the picture, so it stands in for a
            // group only where the group did not either.
            Section::Group
                if scope.fold.is_none()
                    && record.blend == *b"pass"
                    && record.opacity == 255
                    && record.fill_opacity == 255
                    && !record.clipped
                    && bases.get(index) == Some(&false)
                    && !record.has_mask()
                    && record.vector_mask().is_none()
                    && styles::styles(psd, record).is_empty() =>
            {
                let group = LayerGroup {
                    id: Uuid::now_v7(),
                    name: record.name.clone(),
                    label: 0,
                    members: Vec::new(),
                    effects: Vec::new(),
                };
                scope.fold = Some((group, record.visible));
            }
            Section::Group if depth > MAX_GROUP_DEPTH => flat += 1,
            Section::Group => {
                let mut inner = Scope::new(Some(record));
                inner.index = index;
                inner.clip = clip;
                inner.styles = styles::styles(psd, record);
                inner.masks = masks(psd, record);
                inner.matte = record.has_mask().then(|| hidden(index, record));
                scopes.push(inner);
            }
            Section::GroupEnd if flat > 0 => flat -= 1,
            Section::GroupEnd => {
                close(&mut scopes, &mut items, comp_size, rate, out);
            }
            Section::Layer if !record.has_pixels() => {
                let Some((effects, same)) = adjustment(record) else {
                    left_out += 1;
                    continue;
                };
                let mut layer = crate::edits::base_layer(
                    record.name.clone(),
                    LayerKind::Adjustment,
                    out,
                    centred(comp_size.0, comp_size.1),
                );
                dress(&mut layer, record);
                layer.effects = effects;
                layer.masks = masks(psd, record);
                // One that gives Photoshop's picture arrives as it was, with
                // its opacity already in its effects. Any other arrives
                // switched off, since the same numbers give a different
                // picture.
                if same {
                    layer.transform.opacity = Property::fixed(100.0);
                } else {
                    layer.switches.visible = false;
                }
                if !record.has_mask() && (!record.clipped || clip.is_some()) {
                    scope.place_at(layer, index, clip);
                    continue;
                }
                // A mask or a clip says where the adjustment acts. The record
                // reads as that picture, on a hidden layer the adjustment
                // takes as its matte.
                let (item, matte) = hidden(index, record);
                items.push(item);
                layer.matte = Some(alpha_matte(matte.id, Default::default()));
                scope.place_at(layer, index, None);
                scope.place(matte);
            }
            Section::Layer => {
                let id = Uuid::now_v7();
                let kind = match record.fill() {
                    // A fill with nothing hiding any of it stays a colour that
                    // can be changed. Any other is read as a picture.
                    Some(colour) if !record.clipped && !record.has_mask() => {
                        let [r, g, b] = linear(colour);
                        items.push(ProjectItem::Solid(SolidDef {
                            id,
                            name: record.name.clone(),
                            colour: LinearColour([r, g, b, 1.0]),
                            width: psd.width,
                            height: psd.height,
                            extra: serde_json::Map::new(),
                        }));
                        LayerKind::Solid { def: id }
                    }
                    _ => {
                        items.push(footage(id, index, record));
                        LayerKind::Footage { item: id }
                    }
                };
                let mut layer = crate::edits::base_layer(
                    record.name.clone(),
                    kind,
                    out,
                    centred(psd.width, psd.height),
                );
                layer.styles = styles::styles(psd, record);
                layer.masks = masks(psd, record);
                dress(&mut layer, record);
                scope.place_at(layer, index, clip);
            }
        }
    }
    while close(&mut scopes, &mut items, comp_size, rate, out) {}
    let (layers, groups) = scopes
        .pop()
        .map(|root| (root.layers, root.groups))
        .unwrap_or_default();
    let ops = filed(path, items, layers, groups, comp, first_index);
    (ops, left_out)
}

fn dress(layer: &mut Layer, record: &PsdLayer) {
    let undrawn = |s: &EffectInstance| {
        lumit_core::fx::styles::UNRENDERED.contains(&s.effect.match_name.as_str())
    };
    let fill = if layer.styles.iter().all(undrawn) {
        f64::from(record.fill_opacity) / 255.0
    } else {
        1.0
    };
    layer.transform.opacity = Property::fixed(f64::from(record.opacity) / 2.55 * fill);
    layer.blend = blend_of(record.blend);
    layer.switches.visible = record.visible;
}

/// Close the innermost open group: finish the layer group being filled, or
/// turn the scope into a composition and place a Precomp layer of it in the
/// scope around it. False when no group is open.
fn close(
    scopes: &mut Vec<Scope<'_>>,
    items: &mut Vec<ProjectItem>,
    size: (u32, u32),
    rate: FrameRate,
    out: Rational,
) -> bool {
    let Some(top) = scopes.last_mut() else {
        return false;
    };
    if let Some((group, _)) = top.fold.take() {
        if !group.members.is_empty() {
            top.groups.push(group);
        }
        return true;
    }
    let Some(header) = top.header else {
        return false;
    };
    let (Some(scope), Some(around)) = (scopes.pop(), scopes.last_mut()) else {
        return false;
    };
    if scope.layers.is_empty() {
        return true;
    }
    let inner = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: scope.groups,
        beat_grid: None,
        id: Uuid::now_v7(),
        name: header.name.clone(),
        width: size.0,
        height: size.1,
        frame_rate: rate,
        duration: Duration(out),
        background: LinearColour::BLACK,
        work_area: None,
        layers: scope.layers,
        markers: Vec::new(),
        motion_blur: MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let mut layer = crate::edits::base_layer(
        header.name.clone(),
        LayerKind::Precomp { comp: inner.id },
        out,
        crate::edits::centred_transform(f64::from(size.0), f64::from(size.1), size.0, size.1),
    );
    layer.styles = scope.styles;
    layer.masks = scope.masks;
    dress(&mut layer, header);
    // A collapsed Precomp layer lets its layers blend with what is under it, as
    // a group with no blend mode does, but its styles and matte would be lost.
    layer.switches.collapse = header.blend == *b"pass"
        && layer.styles.is_empty()
        && scope.matte.is_none()
        && scope.clip.is_none();
    items.push(ProjectItem::Composition(inner.into()));
    let matte = scope.matte.map(|(item, matte)| {
        items.push(item);
        layer.matte = Some(alpha_matte(matte.id, Default::default()));
        matte
    });
    around.place_at(layer, scope.index, scope.clip);
    if let Some(matte) = matte {
        around.place(matte);
    }
    true
}
