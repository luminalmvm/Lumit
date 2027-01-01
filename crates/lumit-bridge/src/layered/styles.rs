use lumit_core::anim::Property;
use lumit_core::model::{BlendMode, EffectInstance, EffectValue};
use lumit_media::psd::{PsdDocument, PsdLayer};

use super::linear;

fn blend_of_code(code: &str) -> BlendMode {
    match code {
        "Drkn" | "darken" => BlendMode::Darken,
        "Mltp" | "multiply" => BlendMode::Multiply,
        "CBrn" | "colorBurn" => BlendMode::ColourBurn,
        "linearBurn" => BlendMode::LinearBurn,
        "darkerColor" => BlendMode::DarkerColour,
        "linearDodge" | "lddg" => BlendMode::Add,
        "Lghn" | "lighten" => BlendMode::Lighten,
        "Scrn" | "screen" => BlendMode::Screen,
        "CDdg" | "colorDodge" => BlendMode::ColourDodge,
        "lighterColor" => BlendMode::LighterColour,
        "Ovrl" | "overlay" => BlendMode::Overlay,
        "SftL" | "softLight" => BlendMode::SoftLight,
        "HrdL" | "hardLight" => BlendMode::HardLight,
        "linearLight" => BlendMode::LinearLight,
        "vividLight" => BlendMode::VividLight,
        "pinLight" => BlendMode::PinLight,
        "hardMix" => BlendMode::HardMix,
        "Dfrn" | "difference" => BlendMode::Difference,
        "Xclu" | "exclusion" => BlendMode::Exclusion,
        "blendSubtraction" => BlendMode::Subtract,
        "blendDivide" => BlendMode::Divide,
        "H   " | "hue" => BlendMode::Hue,
        "Strt" | "saturation" => BlendMode::Saturation,
        "Clr " | "color" => BlendMode::Colour,
        "Lmns" | "luminosity" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

const STYLES: [(&str, &str, &str); 7] = [
    ("DrSh", "dropShadowMulti", "style_drop_shadow"),
    ("IrSh", "innerShadowMulti", "style_inner_shadow"),
    ("OrGl", "", "style_outer_glow"),
    ("IrGl", "", "style_inner_glow"),
    ("SoFi", "solidFillMulti", "style_colour_overlay"),
    ("FrFX", "frameFXMulti", "style_stroke"),
    ("ChFX", "", "style_satin"),
];

fn first_on(record: &PsdLayer, key: &str, list: &str) -> Option<String> {
    let on = |at: &str| record.number(&format!("{at}/enab"));
    let single = format!("lfx2/{key}");
    if on(&single) == Some(1.0) {
        return Some(single);
    }
    (0..)
        .map(|i| format!("lfx2/{list}/{i}"))
        .map_while(|at| Some((on(&at)?, at)))
        .find(|(on, _)| *on == 1.0)
        .map(|(_, at)| at)
}

/// A style's rows that are plain numbers, and Photoshop's key for each. Sizes
/// are in pixels and the rest in per cent on both sides.
const ROWS: [(&str, &str); 6] = [
    ("opacity", "Opct"),
    ("distance", "Dstn"),
    ("softness", "blur"),
    ("spread", "Ckmt"),
    ("choke", "Ckmt"),
    ("size", "Sz  "),
];

pub(super) fn styles(psd: &PsdDocument, record: &PsdLayer) -> Vec<EffectInstance> {
    let mut out = Vec::new();
    if record.number("lfx2/masterFXSwitch") == Some(0.0) {
        return out;
    }
    for (key, list, name) in STYLES {
        let Some(at) = first_on(record, key, list) else {
            continue;
        };
        let number = |leaf: &str| record.number(&format!("{at}/{leaf}"));
        let code = |leaf: &str| record.code(&format!("{at}/{leaf}"));
        // A glow or a stroke painted with a gradient has no one colour.
        let (Some(red), Some(green), Some(blue)) = (
            number("Clr /Rd  "),
            number("Clr /Grn "),
            number("Clr /Bl  "),
        ) else {
            continue;
        };
        if code("PntT").is_some_and(|paint| paint != "SClr") {
            continue;
        }
        let Some(mut style) = lumit_core::fx::builtins::instantiate(name) else {
            continue;
        };
        // Photoshop measures the light anticlockwise from the right, and a
        // shadow falls away from it. Lumit measures where the shadow falls,
        // clockwise from straight up.
        let light = match number("uglg") {
            Some(shared) if shared != 0.0 => psd.global_angle.or(number("lagl")),
            _ => number("lagl"),
        };
        for param in &mut style.params {
            param.value = match (param.id.as_str(), &param.value) {
                (_, EffectValue::Colour(_)) => {
                    let [r, g, b] = linear([red, green, blue]);
                    EffectValue::Colour([r, g, b, 1.0].map(|c| Property::fixed(f64::from(c))))
                }
                ("direction", _) => match light {
                    Some(light) => EffectValue::Float(Property::fixed(270.0 - light)),
                    None => continue,
                },
                ("knockout", _) => EffectValue::Bool(number("layerConceals") != Some(0.0)),
                ("invert", _) => EffectValue::Bool(number("Invr") == Some(1.0)),
                ("position", _) => EffectValue::Choice(match code("Styl") {
                    Some("InsF") => 1,
                    Some("CtrF") => 2,
                    _ => 0,
                }),
                ("source", _) => EffectValue::Choice(u32::from(code("glwS") == Some("SrcC"))),
                // A style drawn under the layer has nothing to blend with.
                (lumit_core::fx::schema::BLEND_PARAM, _)
                    if !lumit_core::fx::styles::style_is_outer(name) =>
                {
                    let mode = blend_of_code(code("Md  ").unwrap_or_default());
                    let index = BlendMode::ALL.iter().position(|b| *b == mode);
                    EffectValue::Choice(index.unwrap_or(0) as u32)
                }
                // An overlay has no opacity of its own. Its Mix row is it.
                ("mix", _) if key == "SoFi" => match number("Opct") {
                    Some(opacity) => EffectValue::Float(Property::fixed(opacity)),
                    None => continue,
                },
                (id, _) => {
                    let leaf = ROWS.iter().find(|(row, _)| *row == id);
                    match leaf.and_then(|(_, leaf)| number(leaf)) {
                        Some(value) => EffectValue::Float(Property::fixed(value)),
                        None => continue,
                    }
                }
            };
        }
        out.push(style);
    }
    out.extend(gradient_overlay(record));
    out.extend(bevel(psd, record));
    lumit_core::fx::styles::normalise_styles(&mut out);
    out
}

fn gradient_overlay(record: &PsdLayer) -> Option<EffectInstance> {
    let at = first_on(record, "GrFl", "gradientFillMulti")?;
    let number = |leaf: &str| record.number(&format!("{at}/{leaf}"));
    let code = |leaf: &str| record.code(&format!("{at}/{leaf}"));
    let stop = |i: usize| {
        let colour = |key: &str| number(&format!("Grad/Clrs/{i}/Clr /{key}"));
        let rgb = [colour("Rd  ")?, colour("Grn ")?, colour("Bl  ")?];
        Some((number(&format!("Grad/Clrs/{i}/Lctn"))?, linear(rgb)))
    };
    let stops: Vec<(f64, [f32; 3])> = (0..).map_while(stop).collect();
    let first = stops.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let last = stops.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut style = lumit_core::fx::builtins::instantiate("style_gradient_overlay")?;
    let colour = |[r, g, b]: [f32; 3]| {
        EffectValue::Colour([r, g, b, 1.0].map(|c| Property::fixed(f64::from(c))))
    };
    let mode = blend_of_code(code("Md  ").unwrap_or_default());
    let mut rows = vec![
        ("colour_a", colour(first.1)),
        ("colour_b", colour(last.1)),
        (
            "gradient_type",
            EffectValue::Choice(u32::from(code("Type") == Some("Rdl "))),
        ),
        ("reverse", EffectValue::Bool(number("Rvrs") == Some(1.0))),
        (
            "colour_mixing",
            EffectValue::Choice(lumit_core::oklab::CHOSEN_RGB),
        ),
        (
            lumit_core::fx::schema::BLEND_PARAM,
            EffectValue::Choice(BlendMode::ALL.iter().position(|b| *b == mode).unwrap_or(0) as u32),
        ),
    ];
    for (id, value) in [
        ("angle", number("Angl").map(|angle| 90.0 - angle)),
        ("scale", number("Scl ")),
        ("mix", number("Opct")),
    ] {
        if let Some(value) = value {
            rows.push((id, EffectValue::Float(Property::fixed(value))));
        }
    }
    for (id, value) in rows {
        if let Some(param) = style.params.iter_mut().find(|p| p.id == id) {
            param.value = value;
        }
    }
    Some(style)
}

fn bevel(psd: &PsdDocument, record: &PsdLayer) -> Option<EffectInstance> {
    let number = |leaf: &str| record.number(&format!("lfx2/ebbl/{leaf}"));
    let code = |leaf: &str| record.code(&format!("lfx2/ebbl/{leaf}"));
    if number("enab") != Some(1.0) {
        return None;
    }
    let mut style = lumit_core::fx::builtins::instantiate("style_bevel_emboss")?;
    let colour = |key: &str| {
        let rgb = ["Rd  ", "Grn ", "Bl  "].map(|c| number(&format!("{key}/{c}")));
        let [Some(r), Some(g), Some(b)] = rgb else {
            return None;
        };
        let [r, g, b] = linear([r, g, b]);
        Some(EffectValue::Colour(
            [r, g, b, 1.0].map(|c| Property::fixed(f64::from(c))),
        ))
    };
    let choice = |leaf: &str, codes: &[&str]| {
        let at = codes.iter().position(|c| code(leaf) == Some(*c))?;
        Some(EffectValue::Choice(at as u32))
    };
    let float = |value: Option<f64>| value.map(|v| EffectValue::Float(Property::fixed(v)));
    let light = match number("uglg") {
        Some(shared) if shared != 0.0 => psd.global_angle.or(number("lagl")),
        _ => number("lagl"),
    };
    let rows = [
        (
            "bevel_style",
            choice("bvlS", &["OtrB", "InrB", "Embs", "PlEb", "strokeEmboss"]),
        ),
        ("technique", choice("bvlT", &["SfBL", "PrBL", "Slmt"])),
        ("direction", choice("bvlD", &["In  ", "Out "])),
        ("depth", float(number("srgR"))),
        ("size", float(number("blur"))),
        ("softness", float(number("Sftn"))),
        ("angle", float(light.map(|light| 270.0 - light))),
        ("altitude", float(number("Lald"))),
        ("highlight_colour", colour("hglC")),
        ("highlight_opacity", float(number("hglO"))),
        ("shadow_colour", colour("sdwC")),
        ("shadow_opacity", float(number("sdwO"))),
    ];
    for (id, value) in rows {
        let param = style.params.iter_mut().find(|p| p.id == id);
        if let (Some(param), Some(value)) = (param, value) {
            param.value = value;
        }
    }
    Some(style)
}
