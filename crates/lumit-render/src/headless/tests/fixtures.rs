use super::*;

pub(super) fn matrix_layer(
    name: &str,
    kind: LayerKind,
    w: u32,
    h: u32,
) -> lumit_core::model::Layer {
    lumit_core::model::Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: name.into(),
        kind,
        in_point: CompTime(Rational::new(0, 1).unwrap()),
        out_point: CompTime(Rational::new(5, 1).unwrap()),
        start_offset: CompTime(Rational::new(0, 1).unwrap()),
        transform: centred(w, h),
        matte: None,
        parent: None,
        label: 0,
        volume_db: Property::zero(),
        pan: Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        tracking: Default::default(),
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    }
}

pub(super) fn ramp(from: f64, to: f64, over_s: i64) -> Property {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    Property {
        animation: Animation::Keyframed(vec![
            Keyframe {
                time: Rational::new(0, 1).unwrap(),
                value: from,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
            Keyframe {
                time: Rational::new(over_s, 1).unwrap(),
                value: to,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
        ]),
        extra: serde_json::Map::new(),
    }
}

pub(super) fn cards_scene(
    cards: &[([f32; 4], f64, f64, bool)],
    opacity: f64,
) -> (Arc<Document>, Uuid) {
    const ZOOM: f64 = 128.0;
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "Cards", 64, 64);
    let mut camera = matrix_layer(
        "Camera",
        LayerKind::Camera {
            zoom: Property::fixed(ZOOM),
            solve_link: None,
            correction_base: None,
            options: Default::default(),
        },
        64,
        64,
    );
    camera.transform.position_z = Property::fixed(-ZOOM);
    let mut layers = vec![camera];
    for &(colour, z, turn, half) in cards {
        let def = Uuid::now_v7();
        let width = if half { 16 } else { 32 };
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Card".into(),
            colour: LinearColour(colour),
            width,
            height: 32,
            extra: serde_json::Map::new(),
        }));
        let mut card = matrix_layer("Card", LayerKind::Solid { def }, width, 32);
        card.switches.three_d = true;
        if half {
            card.transform.anchor_x = Property::fixed(0.0);
        }
        card.transform.opacity = Property::fixed(opacity);
        card.transform.position_x = Property::fixed(32.0);
        card.transform.position_y = Property::fixed(32.0);
        card.transform.position_z = Property::fixed(z);
        card.transform.rotation_y = Property::fixed(turn);
        layers.push(card);
    }
    doc.comp_mut(comp_id).unwrap().layers = layers;
    (Arc::new(doc), comp_id)
}

pub(super) fn still_item(
    doc: &mut Document,
    dir: &Path,
    bin: &str,
    name: &str,
    source: &str,
) -> Uuid {
    let path = dir.join(name);
    let wrote = std::process::Command::new(bin)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
        .args(["-frames:v", "1"])
        .arg(&path)
        .status()
        .is_ok_and(|s| s.success());
    assert!(wrote, "ffmpeg wrote {name}");
    let id = Uuid::now_v7();
    doc.items
        .push(ProjectItem::Footage(lumit_core::model::FootageItem {
            sequence: None,
            id,
            name: name.into(),
            media: lumit_core::model::MediaRef {
                relative_path: name.into(),
                absolute_path: path.to_string_lossy().into_owned(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
    id
}

pub(super) fn matrix_base(w: u32, h: u32, colour: LinearColour) -> (Document, Uuid, Uuid) {
    let mut doc = Document::new();
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "Base".into(),
        colour,
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let comp_id = Uuid::now_v7();
    let comp = Composition {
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
        id: comp_id,
        name: "Scene".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![matrix_layer("Base", LayerKind::Solid { def: solid }, w, h)],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (doc, comp_id, solid)
}
