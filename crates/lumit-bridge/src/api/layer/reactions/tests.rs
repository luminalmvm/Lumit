use super::*;
use crate::api::state::LumitBridgeState;

const RATE: u32 = 48_000;

fn tone_file() -> Vec<u8> {
    let samples: Vec<i16> = (0..RATE * 2)
        .map(|i| {
            let t = f64::from(i) / f64::from(RATE);
            ((std::f64::consts::TAU * 80.0 * t).sin() * 16_000.0) as i16
        })
        .collect();
    let data = samples.len() as u32 * 2;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    wav
}

#[test]
fn the_window_hears_the_range_it_is_dragged_to_before_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("tone.wav");
    std::fs::write(&song, tone_file()).unwrap();
    let project = LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Scene".into(), None).unwrap();
    let footage = project
        .import_footage(song.to_string_lossy().into_owned())
        .unwrap();
    comp.add_audio_layer(&footage, None).unwrap();
    let sound = comp.get_layers().unwrap().remove(0);
    if !sound.has_audio().unwrap() {
        return;
    }
    comp.add_solid_layer(None).unwrap();
    let solid = comp.get_layers().unwrap().remove(0);
    let rows = vec!["scale_x".to_owned(), "scale_y".to_owned()];
    let hearing = BridgeHearing::Layer(sound.layer_id);
    let effect = solid.react(None, rows, "gate".into(), hearing, 0).unwrap();
    let on = |f| solid.reaction_on(None, "scale_x".into(), f).unwrap();
    let now = on(0).unwrap();
    assert_eq!((now.effect, now.hears), (effect, Some(sound.layer_id)));
    assert!(!now.keyed && !now.shared);
    let fps = comp.composition().unwrap().frame_rate.fps();
    let frame = fps.round() as i64;
    let hear = |band| {
        solid
            .hear_band(band, 0.0, frame, 20.0, 20_000.0, 100)
            .unwrap()
    };
    let kick = hear(now.band);
    assert!(
        kick.sounds && kick.open && kick.level > 0.8,
        "{}",
        kick.level
    );
    let loudest = (0..100).max_by(|a, b| kick.curve[*a].total_cmp(&kick.curve[*b]));
    let hz = 20.0 * 1000f64.powf(loudest.unwrap() as f64 / 100.0);
    assert!((60.0..100.0).contains(&hz), "{hz}");
    let voice = hear(BridgeBand {
        from: 1000.0,
        to: 3000.0,
        ..now.band
    });
    assert!(voice.sounds && !voice.open && voice.level < 0.01);
    assert_eq!(on(0).unwrap().band, now.band, "listening writes nothing");

    solid.aim_band(now.band.id, None).unwrap();
    assert_eq!(on(0).unwrap().hears, None);
    solid.remove_reaction(effect, "scale_x".into()).unwrap();
    assert!(on(0).is_none());
    assert!(solid.get_effects().unwrap().is_empty());
}

#[test]
fn a_shipped_visualiser_arrives_wired_and_opens_in_the_window() {
    let project = LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Scene".into(), None).unwrap();
    let rows = [
        ("Spectrum bars", "intensity", "pulse"),
        ("Kick ring", "scale_x", "pulse"),
        ("Beat particles", "emit_trigger", "gate"),
    ];
    let made = lumit_core::fx::visualisers::visualisers();
    for ((name, text, picture), (row_name, port, reaction)) in made.into_iter().zip(rows) {
        assert_eq!(name, row_name);
        assert!(!picture.is_empty());
        comp.add_solid_layer(None).unwrap();
        let solid = comp.get_layers().unwrap().remove(0);
        solid.paste_effects(text, 0).unwrap();
        let layer = solid.item().unwrap();
        let effect = layer
            .effects
            .iter()
            .find(|e| e.param(port).is_some())
            .unwrap();
        let on = solid.reaction_on(Some(effect.id), port.into(), 0).unwrap();
        let on = on.unwrap_or_else(|| panic!("{name}: nothing drives {port}"));
        assert_eq!(on.reaction.as_deref(), Some(reaction), "{name}");
        assert_eq!(on.hears, None, "{name}");
    }
}
