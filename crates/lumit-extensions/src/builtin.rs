//! The extensions that come with Lumit. Their effects are always there,
//! filed under Lumit's own headings, and are never in a folder, so they can't
//! be removed or go missing. An installed copy of one, registered after,
//! takes its place.
//!
//! Siceliot's picture effects and Reaizzi's Glass, by andrea68, and Lines.

use crate::{lfx_effect, parse};
use lumit_core::fx::lfx::LfxEffect;

macro_rules! shader {
    ($extension:literal, $name:literal) => {
        (
            concat!($name, ".wgsl"),
            include_str!(concat!("../builtin/", $extension, "/", $name, ".wgsl")),
        )
    };
}

const BUILTIN: &[(&str, &[(&str, &str)])] = &[
    (
        include_str!("../builtin/siceliot/extension.json"),
        &[
            shader!("siceliot", "falloff"),
            shader!("siceliot", "conical-gradient"),
            shader!("siceliot", "sweep-gradient"),
            shader!("siceliot", "multi-point-gradient"),
            shader!("siceliot", "gradient-map"),
            shader!("siceliot", "voronoi"),
            shader!("siceliot", "checkerboard"),
            shader!("siceliot", "wave-pattern"),
            shader!("siceliot", "tile-patterns"),
            shader!("siceliot", "chainmail"),
            shader!("siceliot", "woodgrain"),
            shader!("siceliot", "scratches"),
            shader!("siceliot", "flakes"),
            shader!("siceliot", "gabor"),
            shader!("siceliot", "magic"),
            shader!("siceliot", "matrix-effect"),
            shader!("siceliot", "pixel-flow"),
            shader!("siceliot", "sine-wave-fan"),
            shader!("siceliot", "bombing"),
            shader!("siceliot", "weave"),
            shader!("siceliot", "water-drop"),
            shader!("siceliot", "softbox"),
            shader!("siceliot", "halftone"),
            shader!("siceliot", "dithering"),
            shader!("siceliot", "inner-shadow"),
            shader!("siceliot", "erosion"),
            shader!("siceliot", "light-sweep"),
            shader!("siceliot", "lighting"),
            shader!("siceliot", "stripes"),
            shader!("siceliot", "scrape"),
            shader!("siceliot", "bilateral-blur"),
            shader!("siceliot", "bend"),
            shader!("siceliot", "four-point-warp"),
            shader!("siceliot", "displacex"),
            shader!("siceliot", "colorama"),
            shader!("siceliot", "linear-colour-key"),
            shader!("siceliot", "colour-neutraliser"),
            shader!("siceliot", "sphere"),
            shader!("siceliot", "cylinder"),
        ],
    ),
    (
        include_str!("../builtin/lumit-lines/extension.json"),
        &[
            shader!("lumit-lines", "contours"),
            shader!("lumit-lines", "hatch"),
        ],
    ),
    (
        include_str!("../builtin/reaizzi-glass/extension.json"),
        &[shader!("reaizzi-glass", "glass")],
    ),
];

/// The effects of the extensions that come with Lumit, each with its shader,
/// for the engine to register before any installed ones.
#[must_use]
pub fn effects() -> Vec<LfxEffect> {
    let mut all = Vec::new();
    for (manifest, shaders) in BUILTIN {
        let Ok(manifest) = parse(manifest) else {
            continue;
        };
        for effect in &manifest.effects {
            let shader = effect
                .shader
                .as_deref()
                .and_then(|file| shaders.iter().find(|(name, _)| *name == file));
            if let Some((_, text)) = shader {
                all.push(lfx_effect(&manifest.id, effect, (*text).to_owned()));
            }
        }
    }
    all
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    #[test]
    fn displacex_greys_the_ramp_and_map_rows_it_never_reads() {
        use lumit_core::fx::lfx;
        use lumit_core::model::{EffectParam, EffectValue};
        let effect = super::effects()
            .into_iter()
            .find(|e| e.id == "displacex")
            .unwrap();
        let def = lfx::install(effect).unwrap();
        let mut inst = lumit_core::fx::builtins::instantiate("custom_shader").unwrap();
        let mut live = |map: u32, shape: u32| {
            for (id, v) in [("map", map), ("ramp_shape", shape)] {
                inst.params.retain(|p| p.id != id);
                inst.params
                    .push(EffectParam::new(id, EffectValue::Choice(v)));
            }
            let greyed = def.row_state_on(&inst, false).disabled;
            [
                !greyed.contains(&"ramp_angle"),
                !greyed.contains(&"mix_input"),
            ]
        };
        assert_eq!(live(0, 1), [false, false]);
        assert_eq!(live(1, 1), [false, true]);
        assert_eq!(live(2, 0), [false, false]);
        assert_eq!(live(2, 1), [true, false]);
    }

    #[test]
    fn every_built_in_effect_loads_and_compiles() {
        let effects = super::effects();
        assert_eq!(effects.len(), 42);
        for effect in effects {
            lumit_core::fx::lfx::check(&effect)
                .unwrap_or_else(|why| panic!("{}: {why}", effect.id));
            let passes: Vec<&str> = effect.passes.iter().map(|p| p.name.as_str()).collect();
            let program = lumit_core::fx::shader::build_passes(&effect.shader, &passes)
                .unwrap_or_else(|why| panic!("{}: {why:?}", effect.id));
            for (_, text) in &program.passes {
                if let Err(why) = lumit_gpu::fx::custom_shader::validate(text) {
                    panic!("{}: {}", effect.id, program.remap_error(&why));
                }
            }
        }
    }
}
