use lumit_core::anim::Property;
use lumit_core::model::{BlendMode, EffectInstance, EffectValue};
use lumit_media::psd::{PsdDocument, PsdLayer};

use super::linear;

fn blend_of_code(code: &str) -> BlendMode {
    match code {
        "Drkn" => BlendMode::Darken,
        "Mltp" => BlendMode::Multiply,
        "CBrn" => BlendMode::ColourBurn,
        "linearBurn" => BlendMode::LinearBurn,
        "darkerColor" => BlendMode::DarkerColour,
        "linearDodge" => BlendMode::Add,
        "Lghn" => BlendMode::Lighten,
        "Scrn" => BlendMode::Screen,
        "CDdg" => BlendMode::ColourDodge,
        "lighterColor" => BlendMode::LighterColour,
        "Ovrl" => BlendMode::Overlay,
        "SftL" => BlendMode::SoftLight,
        "HrdL" => BlendMode::HardLight,
        "linearLight" => BlendMode::LinearLight,
        "vividLight" => BlendMode::VividLight,
        "pinLight" => BlendMode::PinLight,
        "hardMix" => BlendMode::HardMix,
        "Dfrn" => BlendMode::Difference,
        "Xclu" => BlendMode::Exclusion,
        "blendSubtraction" => BlendMode::Subtract,
        "blendDivide" => BlendMode::Divide,
        "H   " => BlendMode::Hue,
        "Strt" => BlendMode::Saturation,
        "Clr " => BlendMode::Colour,
        "Lmns" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

const STYLES: [(&str, &str); 6] = [
    ("DrSh", "style_drop_shadow"),
    ("IrSh", "style_inner_shadow"),
    ("OrGl", "style_outer_glow"),
    ("IrGl", "style_inner_glow"),
    ("SoFi", "style_colour_overlay"),
    ("FrFX", "style_stroke"),
];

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
    for (key, name) in STYLES {
        let number = |leaf: &str| record.number(&format!("lfx2/{key}/{leaf}"));
        let code = |leaf: &str| record.code(&format!("lfx2/{key}/{leaf}"));
        // A glow or a stroke painted with a gradient has no one colour.
        let (Some(red), Some(green), Some(blue)) = (
            number("Clr /Rd  "),
            number("Clr /Grn "),
            number("Clr /Bl  "),
        ) else {
            continue;
        };
        if number("enab") != Some(1.0) || code("PntT").is_some_and(|paint| paint != "SClr") {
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
    lumit_core::fx::styles::normalise_styles(&mut out);
    out
}
