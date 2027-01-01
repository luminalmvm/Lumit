use lumit_core::mixer::LoudnessTarget;
use lumit_core::model::LinearColour;
use lumit_core::time::{Duration, FrameRate, Rational};

use super::*;
use crate::api::export::{BridgeExportLoudness, BridgeExportSpec};

fn comp(width: u32, height: u32, fps: u32) -> Composition {
    Composition {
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
        id: uuid::Uuid::now_v7(),
        name: "Comp".into(),
        width,
        height,
        frame_rate: FrameRate::new(fps, 1).unwrap(),
        duration: Duration(Rational::new(1, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    }
}

fn library() -> PresetLibrary {
    PresetLibrary::default()
}

fn sent(preset: &str, comp: &Composition) -> BridgeExportOpening {
    let spec = library().get(preset, Some(comp)).unwrap();
    BridgeExportOpening {
        spec: BridgeExportSpec {
            preset: preset.into(),
            range_start_frame: 3,
            range_end_frame: 9,
            open_folder: true,
            ..from_export_spec(&spec).unwrap()
        },
        base: preset.into(),
        resolution: 1,
    }
}

fn after(opening: &BridgeExportOpening, on: &Composition) -> ExportDefaults {
    ExportDefaults {
        last: used(&library(), opening, on).unwrap(),
        ..Default::default()
    }
}

fn opens(stored: &ExportDefaults, comp: &Composition, silent: bool) -> BridgeExportOpening {
    opens_from(library(), stored, comp, silent)
}

fn opens_from(
    library: PresetLibrary,
    stored: &ExportDefaults,
    comp: &Composition,
    silent: bool,
) -> BridgeExportOpening {
    let opens = Opens {
        library,
        comp: Some(comp),
        colour: Some(&ColourState::default()),
        silent: &|| silent,
    };
    let opening = opens.settings(stored).unwrap();
    assert!(opens.preset(stored).is_some());
    opening
}

#[test]
fn a_first_export_opens_on_the_first_preset_in_the_list() {
    let wide = comp(1920, 1080, 24);
    let first = library().list(Some(&wide), &[]).remove(0).name;
    let opening = opens(&ExportDefaults::default(), &wide, false);
    assert_eq!((&opening.spec.preset, &opening.base), (&first, &first));
}

#[test]
fn an_untouched_preset_opens_again_worked_out_for_the_next_composition() {
    let (wide, tall) = (comp(1920, 1080, 120), comp(1080, 1920, 24));
    for row in library().list(None, &[]) {
        if row.name.starts_with("LED") {
            continue;
        }
        let stored = after(&sent(&row.name, &wide), &wide);
        assert_eq!(stored.last, Start::preset(&row.name));
        let opening = opens(&stored, &tall, false);
        let made = library().get(&row.name, Some(&tall)).unwrap();
        assert_eq!(opening.spec.preset, row.name);
        assert_eq!(to_export_spec(&opening.spec, 0, 0).unwrap(), made);
    }
}

#[test]
fn changed_settings_open_as_custom_and_leave_the_last_composition_behind() {
    let (wide, tall) = (comp(1920, 1080, 120), comp(1080, 1920, 24));
    let mut changed = sent("YouTube 4K", &wide);
    changed.spec.bitrate_auto = false;
    changed.spec.bitrate_mbps = 40.0;
    changed.spec.crop_top = 100;
    let stored = after(&changed, &wide);
    assert_eq!(stored.last.changed.len(), 1);
    let opening = opens(&stored, &tall, false);
    assert_eq!((&*opening.spec.preset, &*opening.base), ("", "YouTube 4K"));
    assert_eq!(opening.spec.bitrate_mbps, 40.0);
    assert_eq!((opening.spec.width, opening.spec.height), (2160, 3840));
    assert_eq!((opening.spec.fps, opening.spec.crop_top), (0.0, 0));
    assert_eq!(opening.spec.range_end_frame, -1);

    let mut half = sent("YouTube", &wide);
    (half.spec.width, half.spec.height, half.resolution) = (960, 540, 2);
    let opening = opens(&after(&half, &wide), &tall, false);
    assert_eq!((opening.resolution, opening.spec.width), (2, 0));
    assert_eq!(opening.spec.preset, "");

    let mut typed = sent("YouTube", &wide);
    (typed.spec.width, typed.spec.height) = (1280, 720);
    let stored = after(&typed, &wide);
    assert_eq!(opens(&stored, &wide, false).spec.width, 1280);
    assert_eq!(opens(&stored, &tall, false).spec.width, 0);

    let mut boxed = sent("ProRes 422 HQ", &wide);
    boxed.spec.codec = "prores_hq.mkv.pcm".into();
    let opening = opens(&after(&boxed, &wide), &tall, false);
    assert_eq!(opening.base, "ProRes 422 HQ");
    assert_eq!(opening.spec.codec, "prores_hq.mkv.pcm");
}

#[test]
fn a_crop_taken_off_a_preset_of_one_s_own_stays_off() {
    let wide = comp(1920, 1080, 24);
    let mut cropped = sent("YouTube", &wide);
    cropped.spec.crop_top = 100;
    let mut library = library();
    let spec = to_export_spec(&cropped.spec, 0, 0).unwrap();
    library.put("Mine", spec).unwrap();
    let mut opening = sent("YouTube", &wide);
    opening.base = "Mine".into();
    let last = used(&library, &opening, &wide).unwrap();
    let stored = ExportDefaults {
        last,
        ..Default::default()
    };
    let again = opens_from(library, &stored, &wide, false);
    assert_eq!((&*again.spec.preset, &*again.base), ("", "Mine"));
    assert_eq!(again.spec.crop_top, 0);
}

#[test]
fn sound_off_the_composition_s_loudness_target_stays_off() {
    let mut loud = comp(1920, 1080, 24);
    loud.loudness_target = Some(LoudnessTarget {
        lufs: -14.0,
        true_peak_db: -1.0,
    });
    let quiet = comp(1920, 1080, 24);
    let untouched = after(&sent("YouTube", &loud), &loud);
    assert_eq!(opens(&untouched, &quiet, false).spec.loudness, None);

    let mut off = sent("YouTube", &loud);
    off.spec.loudness = None;
    assert_eq!(opens(&after(&off, &loud), &loud, false).spec.loudness, None);

    let mut own = sent("YouTube", &loud);
    let louder = BridgeExportLoudness {
        lufs: -23.0,
        true_peak_db: -2.0,
    };
    own.spec.loudness = Some(louder);
    let opening = opens(&after(&own, &loud), &quiet, false);
    assert_eq!(opening.spec.loudness, Some(louder));
}

#[test]
fn a_chosen_default_comes_before_what_was_last_used() {
    let wide = comp(1920, 1080, 24);
    let stored = ExportDefaults {
        chosen: Start::preset("GIF"),
        ..after(&sent("YouTube", &wide), &wide)
    };
    assert_eq!(opens(&stored, &wide, false).spec.preset, "GIF");
}

#[test]
fn what_cannot_be_exported_now_gives_way_to_the_first_that_can() {
    let wide = comp(1920, 1080, 24);
    let first = library().list(Some(&wide), &[]).remove(0).name;
    let sound = after(&sent("Sound only", &wide), &wide);
    assert_eq!(opens(&sound, &wide, false).spec.preset, "Sound only");
    assert_eq!(opens(&sound, &wide, true).spec.preset, first);

    let last = |start| ExportDefaults {
        last: start,
        ..Default::default()
    };
    let gone = opens(&last(Start::preset("Deleted since")), &wide, false);
    assert_eq!(gone.spec.preset, first);

    let mut other_project = sent("YouTube", &wide);
    other_project.spec.colour_space = "ACES - Another project's".into();
    let opening = opens(&after(&other_project, &wide), &wide, false);
    assert_eq!(opening.spec.preset, first);

    let newer = Map::from_iter([("format".into(), "a format from later on".into())]);
    let start = Start {
        preset: "YouTube".into(),
        changed: newer,
    };
    assert_eq!(opens(&last(start), &wide, false).spec.preset, first);
}

#[test]
fn a_format_kept_beside_the_preset_is_carried_over() {
    let wide = comp(1920, 1080, 24);
    let kept = |preset: &str, codec: &str| {
        let earlier = ExportDefaults {
            chosen: Start::preset(preset),
            codec: codec.into(),
            ..Default::default()
        };
        carried_over(&library(), earlier)
    };
    assert_eq!(kept("YouTube", "h264").chosen, Start::preset("YouTube"));
    assert_eq!(kept("GIF", "").chosen, Start::preset("GIF"));
    assert!(!kept("", "").chosen.is_set());

    for codec in ["hevc", "prores_4444", "exr", "wav", "gif", "vp9", "av1"] {
        for preset in ["", "YouTube", "Deleted since"] {
            let stored = kept(preset, codec);
            assert!(stored.codec.is_empty());
            let opening = opens(&stored, &wide, false);
            assert_eq!((&*opening.spec.preset, &*opening.spec.codec), ("", codec));
        }
    }
    let alpha = carried_over(
        &library(),
        ExportDefaults {
            codec: "hap_alpha".into(),
            ..Default::default()
        },
    );
    assert_eq!(alpha.chosen.changed["channels"], "RgbAlpha");
}
