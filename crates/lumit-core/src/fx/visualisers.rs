use uuid::Uuid;

use super::builtins;
use crate::anim::Property;
use crate::graph::LayerGraph;
use crate::model::{EffectInstance, EffectValue};
use crate::reactions::{react_at_rate, Ask, Hearing, Reaction, ROOM_KEY};

pub const WHOLE_FRAME: &str = "visualiser_frame";

type Rows<'a> = &'a [(&'a str, f64)];

fn number(e: &mut EffectInstance, id: &str, to: f64) -> Option<()> {
    let row = e.params.iter_mut().find(|p| p.id == id)?;
    row.value = match &row.value {
        EffectValue::Float(_) => EffectValue::Float(Property::fixed(to)),
        EffectValue::Choice(_) => EffectValue::Choice(to as u32),
        EffectValue::Bool(_) => EffectValue::Bool(to != 0.0),
        EffectValue::Seed(_) => EffectValue::Seed(to as u32),
        _ => return None,
    };
    Some(())
}

fn colour(e: &mut EffectInstance, id: &str, [r, g, b]: [f64; 3]) -> Option<()> {
    let row = e.params.iter_mut().find(|p| p.id == id)?;
    row.value = EffectValue::Colour([r, g, b, 1.0].map(Property::fixed));
    Some(())
}

fn made(name: &str, rows: Rows<'_>) -> Option<EffectInstance> {
    let mut e = builtins::instantiate(name)?;
    for (id, to) in rows {
        number(&mut e, id, *to)?;
    }
    e.extra.insert(WHOLE_FRAME.to_owned(), true.into());
    Some(e)
}

fn kick(
    effect: &EffectInstance,
    ports: &[&str],
    reaction: Reaction,
    amount: f64,
    decay: f64,
) -> Option<LayerGraph> {
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: Some(amount),
        at: 0.0,
    };
    let mut graph = react_at_rate(60.0, &LayerGraph::default(), effect, ports, ask).ok()?;
    let band = graph
        .nodes
        .iter_mut()
        .find(|n| n.effect.match_name == super::drivers::frequency_band::MATCH_NAME)?;
    for (id, to) in [("floor", -43.0), ("ceiling", -13.0), ("decay", decay)] {
        number(band, id, to)?;
    }
    Some(graph)
}

fn bars() -> Option<(Vec<EffectInstance>, LayerGraph)> {
    let mut bars = made(
        "audio_spectrum",
        &[
            ("bands", 72.0),
            ("floor", -55.0),
            ("ceiling", -8.0),
            ("smoothing", 1.0),
            ("fall", 0.45),
            ("peaks", 1.0),
            ("from_x", 240.0),
            ("to_x", 1680.0),
            ("from_y", 760.0),
            ("to_y", 760.0),
            ("height", 440.0),
            ("thickness", 12.0),
            ("hue_spread", 90.0),
        ],
    )?;
    colour(&mut bars, "inside_colour", [0.03, 0.18, 1.0])?;
    colour(&mut bars, "outside_colour", [0.1, 0.9, 1.0])?;
    let glow = made("glow", &[("radius", 60.0), ("intensity", 0.6)])?;
    let graph = kick(&glow, &["intensity"], Reaction::Pulse, 1.0, 0.3)?;
    Some((vec![bars, glow], graph))
}

fn ring() -> Option<(Vec<EffectInstance>, LayerGraph)> {
    let mut ring = made(
        "audio_spectrum",
        &[
            ("shape", 2.0),
            ("bands", 120.0),
            ("floor", -55.0),
            ("ceiling", -8.0),
            ("smoothing", 1.0),
            ("fall", 0.35),
            ("from_x", 480.0),
            ("to_x", 1440.0),
            ("height", 170.0),
            ("thickness", 7.0),
            ("hue_spread", 360.0),
        ],
    )?;
    colour(&mut ring, "inside_colour", [1.0, 0.08, 0.35])?;
    colour(&mut ring, "outside_colour", [1.0, 0.45, 0.1])?;
    let glow = made("glow", &[("radius", 45.0), ("intensity", 0.8)])?;
    let mut size = made(
        "transform",
        &[
            ("anchor_x", 960.0),
            ("anchor_y", 540.0),
            ("position_x", 960.0),
            ("position_y", 540.0),
        ],
    )?;
    size.extra.insert(ROOM_KEY.to_owned(), true.into());
    let graph = kick(&size, &["scale_x", "scale_y"], Reaction::Pulse, 18.0, 0.25)?;
    Some((vec![ring, glow, size], graph))
}

fn particles() -> Option<(Vec<EffectInstance>, LayerGraph)> {
    let mut burst = made(
        "particulate",
        &[
            ("emitter_shape", 3.0),
            ("emitter_position_x", 960.0),
            ("emitter_position_y", 540.0),
            ("emitter_size", 40.0),
            ("physical_rate", 40.0),
            ("physical_max_particles", 200_000.0),
            ("burst_mode", 3.0),
            ("emit_burst_count", 2000.0),
            ("launch_spread", 180.0),
            ("particle_speed", 4000.0),
            ("particle_speed_jitter", 70.0),
            ("particle_life", 1.4),
            ("particle_life_jitter", 50.0),
            ("particle_size", 3.0),
            ("particle_size_jitter", 60.0),
            ("weight", 50.0),
            ("brightness", -4.0),
            ("white_hot", 0.0),
            ("ribbon_length", 10.0),
            ("glow", 60.0),
            ("composite_on_original", 0.0),
            ("seed", 7.0),
        ],
    )?;
    colour(&mut burst, "birth_colour", [1.0, 0.75, 0.3])?;
    colour(&mut burst, "second_colour", [1.0, 0.25, 0.3])?;
    colour(&mut burst, "third_colour", [0.9, 0.08, 0.7])?;
    colour(&mut burst, "death_colour", [0.6, 0.05, 1.0])?;
    let graph = kick(&burst, &["emit_trigger"], Reaction::Gate, 1.0, 0.0)?;
    Some((vec![burst], graph))
}

fn written(name: &str, (effects, graph): (Vec<EffectInstance>, LayerGraph)) -> Option<String> {
    let ids: Vec<Uuid> = effects.iter().chain(&graph.nodes).map(|e| e.id).collect();
    let mut wiring = crate::preset::wiring_of(&graph, &effects, &ids[..effects.len()])?;
    wiring.name = name.to_owned();
    wiring.layout.clear();
    wiring.effect_layout.clear();
    let mut text = crate::preset::to_json_wired(name, &effects, Some(wiring)).ok()?;
    for (i, id) in ids.iter().enumerate() {
        let steady = Uuid::from_u128(i as u128 + 1).to_string();
        text = text.replace(&id.to_string(), &steady);
    }
    Some(text)
}

#[must_use]
pub fn visualisers() -> Vec<(&'static str, String, &'static [u8])> {
    let all = [
        (
            "Spectrum bars",
            bars(),
            &include_bytes!("visualisers/spectrum_bars.jpg")[..],
        ),
        (
            "Kick ring",
            ring(),
            &include_bytes!("visualisers/kick_ring.jpg")[..],
        ),
        (
            "Beat particles",
            particles(),
            &include_bytes!("visualisers/beat_particles.jpg")[..],
        ),
    ];
    all.into_iter()
        .filter_map(|(name, made, picture)| Some((name, written(name, made?)?, picture)))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_visualiser_is_built_wired_and_the_same_each_time() {
        let made = visualisers();
        assert_eq!(made.len(), 3);
        assert_eq!(made, visualisers());
        for (name, text, _) in made {
            let preset = crate::preset::from_json(&text).unwrap();
            assert_eq!(preset.name, name);
            let wiring = preset.wiring.unwrap();
            assert_eq!(wiring.effects.len(), preset.effects.len(), "{name}");
            let set = crate::preset::group_instantiated(&wiring, [0.0, 0.0]);
            assert_eq!(set.edges.len(), wiring.edges.len(), "{name}");
            assert!(set.layout.is_empty(), "{name}");
        }
    }

    #[test]
    fn a_visualiser_fits_a_tall_frame() {
        let text = &visualisers()[0].1;
        let mut effects = crate::preset::from_json(text).unwrap().effects;
        crate::fx::particle_presets::fit(text, &mut effects, (1080, 1920), [1080.0, 1920.0]);
        let at = |id: &str| effects[0].float_at(id, 0.0).unwrap();
        assert!((at("from_x") - 135.0).abs() < 1.0, "{}", at("from_x"));
        assert!((at("to_x") - 945.0).abs() < 1.0, "{}", at("to_x"));
        assert!(at("from_y") > 960.0 && at("height") < 260.0);
        assert!(!effects[0].extra.contains_key(WHOLE_FRAME));
    }
}
