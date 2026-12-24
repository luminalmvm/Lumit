//! The property system: the `tdgp`/`tdbs`/`tdb4` trees, their static values,
//! their keyframes, and the specialised nodes hanging off them — effects,
//! masks, shapes, markers, expressions (docs/impl/ae-import.md §7.2).
//!
//! # In plain terms
//!
//! Everything a layer *is*, past its name and its timing, lives in one tree of
//! boxes. A box named `tdgp` is a group (Transform, Masks, Effects); a box
//! named `tdbs` is a single property (Opacity, a blur radius). They alternate
//! with little 40-byte `tdmn` labels: a label, then the thing it names, a
//! label, then the thing it names, ending at the label `ADBE Group End`. So
//! reading a layer's properties is reading that alternation, and recursing
//! wherever the thing named is another group.
//!
//! Three things about it are worth knowing before the code makes sense.
//!
//! - **The file only stores what is not at its default.** A layer nobody moved
//!   has no Position box at all. That is not damage and it is not something to
//!   guess around: the property is simply absent from the capture, exactly as
//!   it is absent from the file, and the mapping layer already treats an absent
//!   property as "use the default" — the same thing After Effects does.
//! - **The stored numbers are not the numbers After Effects reports.** Opacity
//!   is a fraction on disk and a percentage in the DOM; a colour is A,R,G,B in
//!   0–255 on disk and R,G,B,A in 0–1 in the DOM; an effect's point is a
//!   fraction of the layer on disk and pixels in the DOM. Every one of those
//!   conversions is here, in [`resolve`], and is proven against the golden
//!   capture rather than assumed.
//! - **A keyframe's layout depends on what kind of property it belongs to.**
//!   The record size is written in the file (`lhd3`), never assumed, and the
//!   shape of the record is chosen from that size — a one-dimensional key is 48
//!   bytes, a three-dimensional spatial one is 128. A size no table knows makes
//!   the property fall back to its static value *with* a note naming the class,
//!   which is the whole discipline of this route: never a wrong curve.
//!
//! Reimplemented in Rust from `forticheprod/aep_parser` (MIT, licence checked
//! 2026-08-21), read as documentation — `binary/property_chunks.py`,
//! `binary/ldat_chunks.py`, `binary/misc_chunks.py` and `parsers/*.py` are the
//! map. No code is vendored.

mod btdk;
mod feather;
mod gradient;
pub(crate) mod keys;
#[cfg(test)]
use keys::DEFAULT_INFLUENCE;
use keys::{fill_separated, keyframes, records, resolve_ease, time_of};

use serde_json::json;

use super::enums;
use super::rifx::{bit, f32_at, i32_at, text_of, u16_at, u32_at, u8_at, Chunk};
use crate::capture::{Ease, Keyframe, Marker, Mask, Property, Unreadable};

/// `tdb4` field offsets. The record is 124 bytes of fixed layout; only the
/// fields below are read, and everything else is deliberately untouched.
mod tdb4 {
    /// Dimension count (u16).
    pub const DIMENSIONS: usize = 2;
    /// Spatial/static flag byte — bit 3 is "this property is spatial".
    pub const SPATIAL_FLAGS: usize = 5;
    /// "This property carries no numeric value" flag byte, bit 0.
    pub const NO_VALUE_FLAGS: usize = 57;
    /// Type flag byte — bit 3 vector, bit 2 integer, bit 0 colour.
    pub const TYPE_FLAGS: usize = 59;
    /// Whether the property is animated (u8) — what scripting reports as
    /// `timeRemapEnabled` for `ADBE Time Remapping`.
    pub const ANIMATED: usize = 68;
    /// Expression flag byte, bit 0 = the expression is switched *off*.
    pub const EXPRESSION_FLAGS: usize = 119;
}

mod lhd3 {
    /// Number of records (u16).
    pub const COUNT: usize = 10;
    /// Bytes per record (u16). Read, never assumed: it is what says which
    /// class of keyframe the records are.
    pub const ITEM_SIZE: usize = 18;
    /// The list's own type code (u8), which the size is paired with.
    pub const TYPE: usize = 23;
}

/// The properties After Effects stores as a fraction and reports as a
/// percentage. Proven against the golden capture: the file holds Opacity 1.0
/// where the DOM says 100.
const PERCENT: &[&str] = &["ADBE Opacity", "ADBE Scale", "ADBE Mask Opacity"];

/// The display name After Effects writes for a property nobody renamed. It is
/// a sentinel, not a name, so it never reaches the capture.
const UNNAMED: &str = "-_0_/-";

/// The SDK parameter types that are not parameters: a topic heading and its
/// end, and a slot the plug-in declared as carrying nothing. Scripting reports
/// all three as unreadable groups, which is what the capture must say too —
/// the file stores a zero in each, and a zero is not what they mean.
const PARAM_TOPIC: &[u8] = &[13, 14, 15];

/// The SDK parameter type for arbitrary data: Curves' point list, Levels'
/// histogram, Hue/Saturation's channel ranges. The DOM cannot read these at
/// all; the file can, and does, so the bytes come through.
const PARAM_ARBITRARY: u8 = 11;
const PARAM_WHOLE_SLIDER: u8 = 1;
const PARAM_SLIDER: u8 = 2;
const PARAM_ANGLE: u8 = 3;
const PARAM_CHECKBOX: u8 = 4;
const PARAM_COLOUR: u8 = 5;
const PARAM_POINT: u8 = 6;
const PARAM_POPUP: u8 = 7;
const PARAM_FLOAT_SLIDER: u8 = 10;
const PARAM_POINT_3D: u8 = 18;

/// One effect's parameter definitions, by match name — the `pard` records in
/// the effect's own `parT` list. The label is the name scripting reports: a
/// parameter's `tdsn` is sometimes the neighbouring slot's name instead.
pub(crate) type ParamTypes = std::collections::HashMap<String, Param>;

#[derive(Debug)]
pub(crate) struct Param {
    place: usize,
    kind: u8,
    label: String,
    options: Vec<String>,
    default: Option<(&'static str, Vec<f64>)>,
    range: Option<(f64, f64)>,
}

pub(crate) type Definitions = std::collections::HashMap<String, ParamTypes>;

/// What a group needs to know about where it sits, so the values inside it can
/// be put back into the DOM's units.
///
/// All four of the sizes matter: an effect's point, an anchor point and a
/// mask's path are each a fraction of the *layer's* frame. Getting the wrong
/// one puts the mask in the wrong place on a layer that is not comp-sized.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ctx<'a> {
    /// The containing effect's parameter definitions, when there is one, read
    /// from its own `parT` or [`Self::effects`]. Only they tell a real parameter
    /// from a topic heading, and they carry the plug-in's own parameter names.
    pub params: Option<&'a ParamTypes>,
    pub effects: Option<&'a Definitions>,
    /// Keyframe times are a count of these per second of the layer's own time.
    pub timebase: f64,
    /// Composition seconds for each second of the layer's own time.
    pub stretch: f64,
    pub comp: (f64, f64),
    pub layer: (f64, f64),
    /// Whether the layer has a source item at all. A shape, text or null layer
    /// stores its anchor in raw pixels; a footage layer stores a fraction.
    pub has_source: bool,
    pub adjustment: bool,
    /// The layer's start time in seconds — keyframe times are stored relative
    /// to it and reported by scripting in comp time.
    pub start: f64,
    /// Whether the group being read sits inside an effect, which changes how a
    /// two-dimensional value is read.
    pub in_effect: bool,
    /// The comp's layer ids to stacking indices. A property that points at
    /// another layer stores that layer's **id**, and the capture's vocabulary
    /// is the *index* scripting reports — so the one is turned into the other
    /// here, where the map is known, rather than left for a reader that has
    /// no way to tell the two apart.
    pub layers: Option<&'a std::collections::HashMap<u32, u32>>,
    pub masks: Option<&'a [u32]>,
}

impl Ctx<'_> {
    pub(crate) fn for_comp(timebase: f64, size: (f64, f64)) -> Ctx<'static> {
        Ctx {
            params: None,
            effects: None,
            timebase,
            stretch: 1.0,
            comp: size,
            layer: size,
            has_source: false,
            adjustment: false,
            start: 0.0,
            in_effect: false,
            layers: None,
            masks: None,
        }
    }
}

pub(crate) struct Read {
    pub properties: Vec<Property>,
    pub skipped: Vec<Unreadable>,
}

pub(crate) fn mask_ids(group: &Chunk<'_>) -> Vec<u32> {
    let parade = (runs(group).into_iter()).find(|(name, _)| name == "ADBE Mask Parade");
    let Some((_, chunks)) = parade else {
        return Vec::new();
    };
    (chunks.iter().filter(|chunk| chunk.is_list(b"tdgp")))
        .flat_map(runs)
        .filter_map(|(_, chunks)| {
            let facts = chunks.iter().find(|chunk| chunk.id == *b"mkif")?;
            u32_at(facts.body, 8)
        })
        .collect()
}

/// Read one `LIST tdgp`'s children into capture [`Property`] nodes.
///
/// The recursion is bounded for free: [`Chunk::children`] refuses past the
/// container walk's depth cap, so a hostile file that nests groups without end
/// runs out of children rather than out of stack.
pub(crate) fn read_group(group: &Chunk<'_>, ctx: Ctx<'_>) -> Read {
    let mut out = Read {
        properties: Vec::new(),
        skipped: Vec::new(),
    };
    let mut separated: Vec<String> = Vec::new();
    for (match_name, chunks) in runs(group) {
        if let Some((node, is_separated)) = read_node(&match_name, &chunks, ctx, &mut out.skipped) {
            if is_separated {
                separated.push(match_name);
            }
            out.properties.push(node);
        }
    }
    fill_separated(&mut out.properties, &separated, ctx.comp);
    out
}

/// The markers of one layer, out of its `ADBE Marker` property.
///
/// Markers are keyframes whose value is a little record rather than a number,
/// and the capture carries them as their own list rather than in the property
/// tree — which is exactly what the Bridge's walker does with them
/// (docs/impl/ae-import.md §2). A comp's markers live on the hidden `SecL`
/// layer and come through this same function.
pub(crate) fn read_markers(group: &Chunk<'_>, ctx: Ctx<'_>) -> Vec<Marker> {
    let Some((_, chunks)) = runs(group)
        .into_iter()
        .find(|(name, _)| name == "ADBE Marker")
    else {
        return Vec::new();
    };
    let Some(mrst) = chunks.iter().find(|chunk| chunk.is_list(b"mrst")) else {
        return Vec::new();
    };
    let inside: Vec<Chunk<'_>> = mrst.children().ok().collect();

    // The times sit in the ordinary keyframe list; the comments and durations
    // sit beside it in `mrky`, one `Nmrd` per key, in the same order.
    let times: Vec<f64> = inside
        .iter()
        .find(|chunk| chunk.is_list(b"tdbs"))
        .map(|tdbs| {
            records(&tdbs.children().ok().collect::<Vec<_>>())
                .map(|(_, _, list)| list.map(|record| time_of(&record, ctx)).collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .unwrap_or_default();

    let values = inside
        .iter()
        .find(|chunk| chunk.is_list(b"mrky"))
        .map(|mrky| {
            mrky.children()
                .ok()
                .filter(|chunk| chunk.is_list(b"Nmrd"))
                .map(|nmrd| marker_value(&nmrd))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    values
        .into_iter()
        .enumerate()
        .map(|(index, (duration, label, comment, chapter))| Marker {
            t: times.get(index).copied(),
            duration: Some(duration),
            comment: Some(comment),
            chapter: Some(chapter),
            label: Some(label),
        })
        .collect()
}

/// One `Nmrd`: the marker's duration in seconds, its label, its comment and its
/// chapter text. `NmHd` is 20 bytes with the duration in 600ths of a second at
/// offset 8 and the label at 16; the `Utf8` chunks that follow are, in order,
/// comment, chapter, URL, frame target and cue-point name.
fn marker_value(nmrd: &Chunk<'_>) -> (f64, u32, String, String) {
    let inside: Vec<Chunk<'_>> = nmrd.children().ok().collect();
    let head = inside.iter().find(|chunk| chunk.id == *b"NmHd");
    let duration = head
        .and_then(|chunk| u32_at(chunk.body, 8))
        .map_or(0.0, |ticks| f64::from(ticks) / 600.0);
    let label = head
        .and_then(|chunk| u8_at(chunk.body, 16))
        .map_or(0, u32::from);
    let mut texts = inside.iter().filter(|chunk| chunk.id == *b"Utf8");
    let comment = texts.next().map(Chunk::text).unwrap_or_default();
    let chapter = texts.next().map(Chunk::text).unwrap_or_default();
    (duration, label, comment, chapter)
}

/// Split a group's children into `(match name, the chunks it names)` runs.
///
/// A group reads as a `tdsb`, a `tdsn`, then alternating `tdmn` labels and the
/// nodes they name, closed by the label `ADBE Group End`. A run can hold more
/// than one chunk — a mask carries `mkif` beside its group, an arbitrary-data
/// effect parameter carries `aRbs` beside its `tdbs` — so the run keeps them
/// all and the reader picks.
pub(super) fn runs<'a>(group: &Chunk<'a>) -> Vec<(String, Vec<Chunk<'a>>)> {
    let mut out: Vec<(String, Vec<Chunk<'a>>)> = Vec::new();
    let mut open = false;
    for child in group.children().ok() {
        if child.id == *b"tdmn" {
            let name = child.text();
            open = name != "ADBE Group End";
            if open {
                out.push((name, Vec::new()));
            }
        } else if open {
            if let Some(run) = out.last_mut() {
                run.1.push(child);
            }
        }
    }
    out
}

/// One run, as the capture node it describes plus whether it is a
/// dimension-separated leader — or nothing, when the run holds no node that
/// belongs in the capture's property tree.
pub(super) fn read_node(
    match_name: &str,
    chunks: &[Chunk<'_>],
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Option<(Property, bool)> {
    // An effect's index-0 parameter is After Effects' own internal slot and is
    // not exposed by scripting at all, so it must not reach the capture: the
    // effect table is keyed by match name and would see a parameter the DOM
    // never mentions.
    if ctx.in_effect && match_name.ends_with("-0000") {
        return None;
    }
    // The one match name the tree deliberately skips: its keys are markers,
    // and the capture carries those as their own list (docs/impl §2).
    if match_name == "ADBE Marker" {
        return None;
    }

    let list = |kind: &[u8; 4]| chunks.iter().find(|chunk| chunk.is_list(kind));

    if let Some(sspc) = list(b"sspc") {
        return Some((read_effect(match_name, sspc, ctx, skipped), false));
    }
    if let (Some(names), Some(group)) = (list(b"OvG2"), list(b"tdgp")) {
        let node = super::essential::read_overrides(names, group, ctx, skipped);
        return Some((node, false));
    }
    if let Some(group) = list(b"tdgp") {
        return Some((
            read_subgroup(match_name, group, chunks, ctx, skipped),
            false,
        ));
    }
    if let Some(shape) = list(b"om-s") {
        return Some((read_shape(match_name, shape, chunks, ctx, skipped), false));
    }
    if let Some(orientation) = list(b"otst") {
        return Some((
            read_orientation(match_name, orientation, ctx, skipped),
            false,
        ));
    }
    if let Some(tdbs) = list(b"tdbs") {
        let separated = tdbs
            .children()
            .ok()
            .find(|chunk| chunk.id == *b"tdsb")
            .and_then(|chunk| u8_at(chunk.body, 3))
            .is_some_and(|flags| bit(flags, 1));
        return Some((read_leaf(match_name, tdbs, chunks, ctx, skipped), separated));
    }
    if let Some(btds) = list(b"btds") {
        return Some((
            btdk::read_text(match_name, btds, chunks, ctx, skipped),
            false,
        ));
    }
    if let Some(gcst) = list(b"GCst") {
        return Some((
            gradient::read_gradient(match_name, gcst, chunks, ctx),
            false,
        ));
    }
    // A node type from a newer After Effects lands here.
    // Either way the property is named and marked rather than dropped, which is
    // what lets the import report say what was lost.
    let kind = chunks.first().and_then(|chunk| chunk.list_type)?;
    Some((
        unreadable_node(
            match_name,
            &format!("a {} property is not decoded yet", text_of(&kind)),
        ),
        false,
    ))
}

fn read_subgroup(
    match_name: &str,
    group: &Chunk<'_>,
    run: &[Chunk<'_>],
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Property {
    let inside: Vec<Chunk<'_>> = group.children().ok().collect();
    let mut read = read_group(group, ctx);
    skipped.append(&mut read.skipped);

    // The Layer Styles group has no switch of its own: After Effects shows it
    // as on when *any* style below it is on, and its Blending Options row
    // mirrors that. Reading the group's own `tdsb` here says "on" for every
    // layer in the project, which is not what the DOM reports.
    let mut enabled = enabled_of(&inside);
    if match_name == "ADBE Layer Styles" {
        enabled = read.properties.iter().any(|style| {
            style.match_name.as_deref() != Some("ADBE Blend Options Group")
                && style.enabled == Some(true)
        });
        for style in &mut read.properties {
            if style.match_name.as_deref() == Some("ADBE Blend Options Group") {
                style.enabled = Some(enabled);
            }
        }
    }

    let mask = (run.iter())
        .find(|chunk| chunk.id == *b"mkif")
        .map(|chunk| read_mask(chunk.body, &inside));
    if mask.is_some() && ctx.has_source {
        whole_frame_mask(&mut read.properties, ctx.layer);
    }
    Property {
        match_name: Some(match_name.to_string()),
        name: display_name(&inside),
        enabled: Some(enabled),
        mask,
        group: Some(read.properties),
        ..Property::default()
    }
}

fn whole_frame_mask(rows: &mut Vec<Property>, (width, height): (f64, f64)) {
    const SHAPE: &str = "ADBE Mask Shape";
    let blank = |p: &Property| p.value.is_none() && p.keyframes.is_none() && p.unreadable.is_none();
    if (rows.iter()).any(|p| p.match_name.as_deref() == Some(SHAPE) && !blank(p)) {
        return;
    }
    rows.retain(|p| p.match_name.as_deref() != Some(SHAPE));
    let still = [[0.0; 2]; 4];
    rows.push(Property {
        match_name: Some(SHAPE.to_string()),
        value_type: Some("shape".to_string()),
        value: Some(json!({
            "vertices": [[0.0, 0.0], [0.0, height], [width, height], [width, 0.0]],
            "in_tangents": still,
            "out_tangents": still,
            "closed": true,
        })),
        ..Property::default()
    });
}

/// An effect instance: its parameters are an ordinary group, its display name
/// is the `fnam` chunk, and its on/off switch is the group's own `tdsb`.
pub(super) fn read_effect(
    match_name: &str,
    sspc: &Chunk<'_>,
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Property {
    let inside: Vec<Chunk<'_>> = sspc.children().ok().collect();
    let name = inside
        .iter()
        .find(|chunk| chunk.id == *b"fnam")
        .and_then(|chunk| chunk.children().ok().find(|c| c.id == *b"Utf8"))
        .map(|chunk| chunk.text())
        .filter(|name| !name.trim().is_empty());

    let own = inside
        .iter()
        .find(|chunk| chunk.is_list(b"parT"))
        .map(read_param_types)
        .filter(|types| !types.is_empty());
    let inner = Ctx {
        in_effect: true,
        layer: if ctx.adjustment { ctx.comp } else { ctx.layer },
        params: own.as_ref().or_else(|| ctx.effects?.get(match_name)),
        ..ctx
    };

    let (children, enabled, own_name) = match inside.iter().find(|chunk| chunk.is_list(b"tdgp")) {
        Some(group) => {
            let params: Vec<Chunk<'_>> = group.children().ok().collect();
            let mut read = read_group(group, inner);
            skipped.append(&mut read.skipped);
            (read.properties, enabled_of(&params), display_name(&params))
        }
        None => (Vec::new(), true, None),
    };
    let children = with_defaults(children, inner);
    // A pseudo effect leaves `fnam` empty and keeps the name its maker gave
    // it on the parameter group, which is the name expressions ask for.
    let name = name.or(own_name.filter(|name| !name.trim().is_empty()));

    Property {
        match_name: Some(match_name.to_string()),
        name,
        enabled: Some(enabled),
        group: Some(children),
        ..Property::default()
    }
}

fn with_defaults(mut children: Vec<Property>, ctx: Ctx<'_>) -> Vec<Property> {
    let Some(params) = ctx.params else {
        return children;
    };
    for (name, param) in params {
        let Some((value_type, raw)) = &param.default else {
            continue;
        };
        if children.iter().any(|p| p.match_name.as_ref() == Some(name)) {
            continue;
        }
        let colour = *value_type == "colour";
        let scale = scale_of(name, colour, raw.len(), ctx);
        children.push(Property {
            match_name: Some(name.clone()),
            name: Some(param.label.clone()).filter(|l| !l.trim().is_empty()),
            value_type: Some((*value_type).to_string()),
            value: resolve(raw, raw.len(), colour, &scale),
            options: Some(param.options.clone()).filter(|o| !o.is_empty()),
            control: control_of(param.kind),
            range: param.range,
            ..Property::default()
        });
    }
    children.sort_by_key(|p| {
        p.match_name
            .as_ref()
            .and_then(|name| params.get(name))
            .map_or(usize::MAX, |param| param.place)
    });
    children
}

fn control_of(kind: u8) -> Option<String> {
    Some(
        match kind {
            PARAM_SLIDER | PARAM_FLOAT_SLIDER => "slider",
            PARAM_ANGLE => "angle",
            PARAM_CHECKBOX => "checkbox",
            PARAM_POPUP => "popup",
            _ => return None,
        }
        .to_string(),
    )
}

fn default_of(body: &[u8], kind: u8) -> Option<(&'static str, Vec<f64>)> {
    const CANNOT_KEY: u32 = 1;
    let fixed = |at: usize| i32_at(body, at).map(|v| f64::from(v) / 65536.0);
    let long = |at: usize| {
        let bytes = body.get(at..at + 8)?;
        Some(f64::from_be_bytes(bytes.try_into().ok()?))
    };
    let slider = matches!(
        kind,
        PARAM_WHOLE_SLIDER | PARAM_SLIDER | PARAM_ANGLE | PARAM_FLOAT_SLIDER
    );
    if slider && bit(u8_at(body, 51)?, CANNOT_KEY) {
        return None;
    }
    let one = |v: f64| Some(("float", vec![v]));
    match kind {
        PARAM_WHOLE_SLIDER => one(f64::from(i32_at(body, 140)?)),
        PARAM_SLIDER => one(fixed(140)?),
        PARAM_ANGLE => one(fixed(60)?),
        PARAM_CHECKBOX => one(f64::from(u8_at(body, 60)?)),
        PARAM_POPUP => one(f64::from(u16_at(body, 62)?)),
        PARAM_FLOAT_SLIDER => one(f64::from(f32_at(body, 120)?)),
        PARAM_COLOUR => Some((
            "colour",
            body.get(60..64)?.iter().map(|c| f64::from(*c)).collect(),
        )),
        PARAM_POINT => Some(("point", vec![fixed(68)? / 100.0, fixed(72)? / 100.0])),
        PARAM_POINT_3D => Some((
            "point3",
            vec![long(80)? / 100.0, long(88)? / 100.0, long(96)? / 100.0],
        )),
        _ => None,
    }
}

fn range_of(body: &[u8], kind: u8) -> Option<(f64, f64)> {
    Some(match kind {
        PARAM_WHOLE_SLIDER => (i32_at(body, 132)?.into(), i32_at(body, 136)?.into()),
        PARAM_SLIDER => (
            f64::from(i32_at(body, 132)?) / 65536.0,
            f64::from(i32_at(body, 136)?) / 65536.0,
        ),
        PARAM_FLOAT_SLIDER => (f32_at(body, 112)?.into(), f32_at(body, 116)?.into()),
        _ => return None,
    })
}

pub(crate) fn read_definitions(root: &[Chunk<'_>]) -> Definitions {
    root.iter()
        .filter(|chunk| chunk.is_list(b"EfdG"))
        .flat_map(|table| table.children().ok())
        .filter(|chunk| chunk.is_list(b"EfDf"))
        .filter_map(|entry| {
            let inside: Vec<Chunk<'_>> = entry.children().ok().collect();
            let name = inside.iter().find(|chunk| chunk.id == *b"tdmn")?.text();
            let sspc = inside.iter().find(|chunk| chunk.is_list(b"sspc"))?;
            let part = sspc.children().ok().find(|chunk| chunk.is_list(b"parT"))?;
            Some((name, read_param_types(&part)))
        })
        .collect()
}

/// One effect's `parT` list: alternating `tdmn` match names and 148-byte
/// `pard` definitions, of which the SDK parameter type at byte 15 and the
/// 32-byte name at 16 are read.
fn read_param_types(part: &Chunk<'_>) -> ParamTypes {
    let mut out = ParamTypes::new();
    let mut named: Option<String> = None;
    let mut last: Option<String> = None;
    for child in part.children().ok() {
        if child.id == *b"tdmn" {
            named = Some(child.text());
        } else if child.id == *b"pard" {
            if let (Some(name), Some(kind)) = (named.take(), u8_at(child.body, 15)) {
                let label = child.body.get(16..48).map(text_of).unwrap_or_default();
                out.insert(
                    name.clone(),
                    Param {
                        place: out.len(),
                        kind,
                        label,
                        options: Vec::new(),
                        default: default_of(child.body, kind),
                        range: range_of(child.body, kind),
                    },
                );
                last = Some(name);
            }
        } else if child.id == *b"pdnm" {
            if let Some(slot) = last.as_ref().and_then(|name| out.get_mut(name)) {
                slot.options = super::essential::options_of(&child);
            }
        }
    }
    out
}

/// A mask's own facts, out of the 48-byte `mkif` record beside its group. The
/// RotoBezier flag is not in there — it is the Mask Shape property's `tdsb`.
fn read_mask(body: &[u8], inside: &[Chunk<'_>]) -> Mask {
    let roto = inside
        .iter()
        .position(|chunk| chunk.id == *b"tdmn" && chunk.text() == "ADBE Mask Shape")
        .and_then(|at| inside.get(at + 1))
        .and_then(|shape| shape.children().ok().find(|chunk| chunk.is_list(b"tdbs")))
        .and_then(|tdbs| tdbs.children().ok().find(|chunk| chunk.id == *b"tdsb"))
        .and_then(|tdsb| u8_at(tdsb.body, 0))
        .is_some_and(|flag| flag != 0);

    Mask {
        mode: u16_at(body, 6).map(|code| enums::mask_mode(u32::from(code))),
        inverted: u8_at(body, 0).map(|flag| flag != 0),
        roto_bezier: Some(roto),
        locked: u8_at(body, 1).map(|flag| flag != 0),
        colour: match (u8_at(body, 45), u8_at(body, 46), u8_at(body, 47)) {
            (Some(r), Some(g), Some(b)) => Some(vec![
                f64::from(r) / 255.0,
                f64::from(g) / 255.0,
                f64::from(b) / 255.0,
            ]),
            _ => None,
        },
    }
}

/// A bezier path property — a mask's outline, or a shape layer's path.
///
/// The `om-s` container holds the ordinary property metadata in a `tdbs` and
/// the path values beside it in `omks`, one `shap` per keyframe (or one for a
/// still path). The two are joined by position: key *n*'s time and easing come
/// from the `tdbs`, its value from the *n*th `shap`.
fn read_shape(
    match_name: &str,
    oms: &Chunk<'_>,
    run: &[Chunk<'_>],
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Property {
    let inside: Vec<Chunk<'_>> = oms.children().ok().collect();
    let paths: Vec<serde_json::Value> = inside
        .iter()
        .find(|chunk| chunk.is_list(b"omks"))
        .map(|omks| {
            omks.children()
                .ok()
                .filter(|chunk| chunk.is_list(b"shap"))
                .map(|shap| read_path(&shap, ctx, match_name == "ADBE Mask Shape"))
                .collect()
        })
        .unwrap_or_default();

    let Some(tdbs) = inside.iter().find(|chunk| chunk.is_list(b"tdbs")) else {
        return unreadable_node(match_name, "a path property has no metadata record");
    };

    let mut leaf = read_leaf(match_name, tdbs, run, ctx, skipped);
    leaf.value_type = Some("shape".to_string());
    leaf.unreadable = None;
    match leaf.keyframes.as_mut() {
        Some(keys) => {
            for (key, path) in keys.iter_mut().zip(paths.iter()) {
                key.v = Some(path.clone());
            }
            leaf.value = None;
        }
        None => leaf.value = paths.first().cloned(),
    }
    leaf
}

/// One `shap`: a bounding box in `shph` and a run of normalised points.
///
/// Every three points are one cycle — vertex, the vertex's *out* tangent, then
/// the *in* tangent of the next vertex — and each point is a fraction of the
/// bounding box. A mask's box is itself a fraction of the layer, so its points
/// are scaled twice; a shape layer's box is already in pixels.
fn read_path(shap: &Chunk<'_>, ctx: Ctx<'_>, mask: bool) -> serde_json::Value {
    let inside: Vec<Chunk<'_>> = shap.children().ok().collect();
    let Some(header) = inside.iter().find(|chunk| chunk.id == *b"shph") else {
        return json!({ "vertices": [], "in_tangents": [], "out_tangents": [], "closed": false });
    };
    let closed = !bit(u8_at(header.body, 3).unwrap_or_default(), 3);
    let box_of = |at: usize| f64::from(f32_at(header.body, at).unwrap_or_default());
    let (left, top, right, bottom) = (box_of(4), box_of(8), box_of(12), box_of(16));

    let points: Vec<(f64, f64)> = records(&inside)
        .and_then(|(_, size, items)| {
            // A shape point is a pair of big-endian f32s; anything else is a
            // layout this reader does not know, and an empty path is honest.
            (size == 8).then(|| {
                items
                    .map(|point| {
                        (
                            f64::from(f32_at(&point, 0).unwrap_or_default()),
                            f64::from(f32_at(&point, 4).unwrap_or_default()),
                        )
                    })
                    .collect()
            })
        })
        .unwrap_or_default();

    // Mask space is the layer's, not the comp's — a mask on a layer smaller
    // than its comp reads at the wrong scale otherwise. A shape layer's box is
    // already in pixels.
    let (width, height) = match (mask, ctx.has_source) {
        (false, _) => (1.0, 1.0),
        (true, true) => ctx.layer,
        (true, false) => (1.0, 1.0),
    };
    let at = |index: usize| {
        let (x, y) = points
            .get(index % points.len().max(1))
            .copied()
            .unwrap_or((0.0, 0.0));
        [
            (left * (1.0 - x) + right * x) * width,
            (top * (1.0 - y) + bottom * y) * height,
        ]
    };

    let mut vertices = Vec::new();
    let mut in_tangents = Vec::new();
    let mut out_tangents = Vec::new();
    for index in (0..points.len()).step_by(3) {
        let vertex = at(index);
        let out = at(index + 1);
        let incoming = at((index + points.len() - 1) % points.len());
        vertices.push(vertex);
        out_tangents.push([out[0] - vertex[0], out[1] - vertex[1]]);
        in_tangents.push([incoming[0] - vertex[0], incoming[1] - vertex[1]]);
    }

    let path = json!({
        "vertices": vertices,
        "in_tangents": in_tangents,
        "out_tangents": out_tangents,
        "closed": closed,
    });
    feather::with_points(path, &inside)
}

/// A 3D Orientation, which After Effects wraps in its own `otst` container so
/// that the three angles can be stored as one quantity. The value is the
/// `otda` record inside `otky`; the `tdbs` beside it carries the metadata.
fn read_orientation(
    match_name: &str,
    otst: &Chunk<'_>,
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Property {
    let inside: Vec<Chunk<'_>> = otst.children().ok().collect();
    let Some(tdbs) = inside.iter().find(|chunk| chunk.is_list(b"tdbs")) else {
        return unreadable_node(match_name, "an orientation property has no metadata record");
    };
    let mut leaf = read_leaf(match_name, tdbs, &[], ctx, skipped);
    // One `otda` per keyframe, in key order, and a single one when the
    // property is still. The `tdbs` beside them carries the times and the
    // eases but *not* the angles, so a keyframed orientation read from `tdbs`
    // alone is a row of zeroes — the angles only exist here.
    let angles: Vec<Vec<f64>> = inside
        .iter()
        .find(|chunk| chunk.is_list(b"otky"))
        .into_iter()
        .flat_map(|otky| otky.children().flatten())
        .filter(|chunk| chunk.id == *b"otda")
        .map(|otda| doubles(otda.body))
        .filter(|a| a.len() >= 3)
        .collect();
    if let Some(first) = angles.first() {
        leaf.value = Some(json!(first.get(..3).unwrap_or_default()));
        leaf.value_type = Some("point3".to_string());
        leaf.unreadable = None;
    }
    if let Some(keys) = leaf.keyframes.as_mut() {
        if keys.len() == angles.len() {
            for (key, angle) in keys.iter_mut().zip(&angles) {
                key.v = Some(json!(angle.get(..3).unwrap_or_default()));
            }
        }
    }
    leaf
}

fn read_leaf(
    match_name: &str,
    tdbs: &Chunk<'_>,
    run: &[Chunk<'_>],
    ctx: Ctx<'_>,
    skipped: &mut Vec<Unreadable>,
) -> Property {
    let inside: Vec<Chunk<'_>> = tdbs.children().ok().collect();
    let meta = inside.iter().find(|chunk| chunk.id == *b"tdb4");
    let m = meta.map(|chunk| chunk.body).unwrap_or_default();

    let dimensions = usize::from(u16_at(m, tdb4::DIMENSIONS).unwrap_or(1)).clamp(1, 16);
    let flags = u8_at(m, tdb4::TYPE_FLAGS).unwrap_or_default();
    let colour = bit(flags, 0);
    let spatial = bit(u8_at(m, tdb4::SPATIAL_FLAGS).unwrap_or_default(), 3);
    let no_value = bit(u8_at(m, tdb4::NO_VALUE_FLAGS).unwrap_or_default(), 0);

    let mut node = Property {
        match_name: Some(match_name.to_string()),
        name: display_name(&inside),
        ..Property::default()
    };

    // A property that points at another layer, or at a mask, stores the
    // reference rather than a number; scripting reports it as an index and the
    // capture's vocabulary has its own word for each.
    if let Some(reference) = inside.iter().find(|chunk| chunk.id == *b"tdli") {
        node.value_type = Some("mask".to_string());
        let id = u32_at(reference.body, 0).unwrap_or_default();
        node.value = Some(json!(match ctx.masks {
            Some(ids) => ids.iter().position(|own| *own == id).map_or(0, |at| at + 1),
            None => id as usize,
        }));
        return node;
    }
    if let Some(reference) = inside.iter().find(|chunk| chunk.id == *b"tdpi") {
        // Stored as the target's layer id; reported as its stacking index. A
        // zero is After Effects' "None", and an id no layer in this comp
        // claims stays zero rather than becoming somebody else's index.
        let id = u32_at(reference.body, 0).unwrap_or_default();
        let index = match (id, ctx.layers) {
            (0, _) => 0,
            (id, Some(map)) => map.get(&id).copied().unwrap_or_default(),
            (id, None) => id,
        };
        node.value_type = Some("layer".to_string());
        node.value = Some(json!(index));
        return node;
    }

    // What the effect said this slot is. A topic heading and a declared-empty
    // slot are not parameters at all, and the zero the file stores in each is
    // not a value — scripting reports both as unreadable, and so does this.
    let declared = ctx.params.and_then(|table| table.get(match_name));
    if let Some(label) = declared
        .map(|param| &param.label)
        .filter(|l| !l.trim().is_empty())
    {
        node.name = Some(label.clone());
    }
    node.options = declared
        .map(|param| param.options.clone())
        .filter(|options| !options.is_empty());
    let declared = declared.map(|param| param.kind);
    node.control = declared.and_then(control_of);
    let end = |id: &[u8; 4]| {
        inside
            .iter()
            .find(|chunk| chunk.id == *id)
            .and_then(|chunk| doubles(chunk.body).first().copied())
    };
    node.range = end(b"tdum").zip(end(b"tduM"));
    if declared.is_some_and(|kind| PARAM_TOPIC.contains(&kind)) {
        node.value_type = Some("group".to_string());
        node.unreadable =
            Some("an effect topic heading, which carries no value of its own".to_string());
        return node;
    }

    // An arbitrary-data parameter — Curves' point list, Levels' histogram. The
    // DOM cannot read it at all, but the bytes *are* in the file, so
    // they are carried as hex beside a note saying what they are. Decoding them
    // is a stretch goal, not a promise.
    let animated = u8_at(m, tdb4::ANIMATED).is_some_and(|flag| flag != 0);
    if no_value || declared == Some(PARAM_ARBITRARY) {
        if let Some(blob) = run.iter().find(|chunk| chunk.is_list(b"aRbs")) {
            let bytes: Vec<u8> = blob
                .children()
                .ok()
                .find(|chunk| chunk.id == *b"aRbp")
                .map_or_else(Vec::new, |chunk| chunk.body.to_vec());
            node.value_type = Some("custom_blob".to_string());
            node.value = Some(json!({ "bytes": hex(&bytes) }));
            let keys = blob
                .children()
                .ok()
                .filter(|chunk| chunk.id == *b"aRbp")
                .count();
            if keys > 1 {
                node.value = Some(json!({ "bytes": hex(&bytes), "keys": keys }));
            }
            node.unreadable = Some(format!(
                "arbitrary data: {} bytes carried undecoded",
                bytes.len()
            ));
            return node;
        }
        // Declared as carrying nothing, and carrying nothing: a media
        // replacement slot, a plug-in's own bookkeeping. Scripting reports
        // these as unreadable groups, and the zero the file stores is not a
        // value to hand on in their place. An *animated* one is a different
        // thing — a mask path's own keys are recorded this way, and its values
        // live in a container beside it — so it falls through.
        if !animated {
            node.value_type = Some("group".to_string());
            node.unreadable = Some("the property carries no value of its own".to_string());
            return node;
        }
    }

    node.value_type = Some(
        match (colour, dimensions) {
            (true, _) => "colour",
            (false, 1) => "float",
            (false, 2) => "point",
            (false, 3) => "point3",
            _ => "other",
        }
        .to_string(),
    );

    // The expression is a plain `Utf8` beside the value, and whether it is
    // *on* is a flag in the metadata — a disabled expression is still stored,
    // which is exactly why the DOM reports both.
    if let Some(source) = inside.iter().find(|chunk| chunk.id == *b"Utf8") {
        let text = source.text();
        if !text.is_empty() {
            node.expression = Some(text);
            node.expression_enabled = Some(!bit(
                u8_at(m, tdb4::EXPRESSION_FLAGS).unwrap_or_default(),
                0,
            ));
        }
    }

    let scale = scale_of(match_name, colour, dimensions, ctx);

    if animated {
        match keyframes(&inside, dimensions, colour, spatial, &scale, ctx) {
            Ok(mut keys) => {
                resolve_ease(
                    &mut keys,
                    ctx.stretch,
                    spatial,
                    no_value || match_name == "ADBE Orientation",
                );
                node.keyframes = Some(keys);
                return node;
            }
            Err(why) => {
                node.unreadable = Some(why.clone());
                skipped.push(Unreadable {
                    path: Some(match_name.to_string()),
                    match_name: Some(match_name.to_string()),
                    error: Some(why),
                    ..Unreadable::default()
                });
            }
        }
    }

    node.value = inside
        .iter()
        .find(|chunk| chunk.id == *b"cdat")
        .map(|chunk| doubles(chunk.body))
        .and_then(|raw| resolve(&raw, dimensions, colour, &scale));
    node
}

/// The per-axis multiplier that turns the file's stored numbers into the
/// numbers scripting reports.
///
/// Three separate conventions land here, and each of them was measured against
/// the golden capture rather than assumed:
///
/// - a **percent** property (Opacity, Scale, Mask Opacity) is a fraction on
///   disk;
/// - an **effect's point** is a fraction of the *layer's* frame. After
///   Effects runs an effect on the layer, so an effect's point is a point in
///   the layer's own raster and the file normalises it against that raster —
///   the same rule the anchor point and the mask path below already follow,
///   they being the only other normalised values in the format. Reading it
///   against the *composition* agrees exactly while a layer is the comp's size,
///   which is why it went unseen: put a 2560 × 1088 precomp in a 1920 × 816
///   comp and a Transform effect's Position arrives at 0.75 of where After
///   Effects has it while its Anchor Point — absent from the file, so written
///   in at the layer's centre by the mapping layer — arrives at the right
///   place, which shifts a picture nobody moved.
/// - an **anchor point** is a fraction of the *layer's source* — but only when
///   the layer has one. A shape, text or null layer stores it in raw pixels,
///   and scaling that by anything at all moves the layer's pivot.
fn scale_of(match_name: &str, colour: bool, dimensions: usize, ctx: Ctx<'_>) -> Vec<f64> {
    if PERCENT.contains(&match_name) {
        return vec![100.0; dimensions];
    }
    if match_name == "ADBE Anchor Point" && ctx.has_source {
        return vec![ctx.layer.0, ctx.layer.1, ctx.layer.1];
    }
    if ctx.in_effect && !colour && (2..=3).contains(&dimensions) {
        // `layer` is the comp's size for a layer with no source of its own —
        // a shape, a text, a null — which is the frame After Effects draws
        // those at and exactly what `map::Conv::size` falls back to.
        return vec![ctx.layer.0, ctx.layer.1, ctx.layer.1];
    }
    Vec::new()
}

/// One stored value, as the DOM reports it.
///
/// A colour is the odd one out: the file writes alpha first and every channel
/// in 0–255, while scripting hands back red first in 0–1.
fn resolve(
    raw: &[f64],
    dimensions: usize,
    colour: bool,
    scale: &[f64],
) -> Option<serde_json::Value> {
    let taken = raw.get(..dimensions)?;
    if colour && taken.len() == 4 {
        let channel = |at: usize| taken.get(at).copied().unwrap_or_default() / 255.0;
        return Some(json!([channel(1), channel(2), channel(3), channel(0)]));
    }
    let scaled: Vec<f64> = taken
        .iter()
        .enumerate()
        .map(|(axis, value)| value * scale.get(axis).copied().unwrap_or(1.0))
        .collect();
    if dimensions == 1 {
        return scaled.first().map(|value| json!(value));
    }
    Some(json!(scaled))
}

fn display_name(inside: &[Chunk<'_>]) -> Option<String> {
    let name = inside
        .iter()
        .find(|chunk| chunk.id == *b"tdsn")
        .and_then(|tdsn| tdsn.children().ok().find(|chunk| chunk.id == *b"Utf8"))
        .map(|chunk| chunk.text())?;
    (name != UNNAMED).then_some(name)
}

/// A group's on/off switch: `tdsb`'s fourth byte, bit 0. This is what carries
/// an effect instance's enabled state (docs/11 §2.2 item 9).
fn enabled_of(inside: &[Chunk<'_>]) -> bool {
    inside
        .iter()
        .find(|chunk| chunk.id == *b"tdsb")
        .and_then(|chunk| u8_at(chunk.body, 3))
        .is_some_and(|flags| bit(flags, 0))
}

fn unreadable_node(match_name: &str, why: &str) -> Property {
    Property {
        match_name: Some(match_name.to_string()),
        value_type: Some("other".to_string()),
        unreadable: Some(why.to_string()),
        ..Property::default()
    }
}

/// A run of big-endian f64s, as many as fit.
fn doubles(body: &[u8]) -> Vec<f64> {
    body.chunks_exact(8)
        .map(|raw| {
            let mut bytes = [0_u8; 8];
            bytes.copy_from_slice(raw);
            f64::from_be_bytes(bytes)
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0F)]));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
