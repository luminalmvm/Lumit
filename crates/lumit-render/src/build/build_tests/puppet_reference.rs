use crate::build::build_comp_draws;
use crate::decode::CompLayerPixels;
use crate::draw::DrawSource;
use crate::plan::{plan_comp_frame, Quality};
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::model::{
    Composition, Document, FootageItem, LayerKind, LinearColour, MediaRef, ProjectItem,
    TransformGroup,
};
use lumit_core::puppet::{PuppetBlock, PuppetPin, PuppetPinKind};
use lumit_core::time::{Duration, FrameRate, Rational};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[test]
fn a_puppet_on_footage_cuts_its_mesh_from_the_reference_frame() {
    let item = Uuid::now_v7();
    let mut layer = lumit_core::edits::base_layer(
        "f".into(),
        LayerKind::Footage { item },
        Rational::new(2, 1).unwrap(),
        TransformGroup::default(),
    );
    let mut block = PuppetBlock::new(Rational::ZERO);
    let mut dragged = PuppetPin::new(PuppetPinKind::Position, "a", 10.0, 32.0);
    let key = |time: Rational, value: f64| Keyframe {
        time,
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    dragged.y.animation = Animation::Keyframed(vec![
        key(Rational::ZERO, 32.0),
        key(Rational::new(1, 2).unwrap(), 40.0),
    ]);
    let held = PuppetPin::new(PuppetPinKind::Position, "b", 32.0, 32.0);
    block.pins = vec![dragged, held];
    layer.puppet = Some(block);
    let id = layer.id;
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
        id: Uuid::now_v7(),
        name: "c".into(),
        width: 64,
        height: 64,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(2, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![layer],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "f".into(),
        media: MediaRef {
            relative_path: "f.mp4".into(),
            absolute_path: "/f.mp4".into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let doc = Arc::new(doc);
    let probe = crate::source::SourceProbe::Video {
        fps: 30.0,
        width: 64,
        height: 64,
        frames: 60,
        audio: false,
    };
    let probes: HashMap<Uuid, crate::source::SourceProbe> = [(item, probe)].into_iter().collect();
    let jobs = plan_comp_frame(&doc, &comp, 0.5, Quality::default(), &probes);
    let job = &jobs[0];

    let pixels = |frame: usize| {
        let left = if frame == 0 { 4 } else { 28 };
        let mut rgba = vec![0u8; 64 * 64 * 4];
        for y in 16..48 {
            rgba[(y * 64 + left) * 4..][..32 * 4].fill(255);
        }
        CompLayerPixels {
            layer: id,
            at: job.at,
            elsewhere: Vec::new(),
            width: 64,
            height: 64,
            source: crate::decode::source::DecodedSource::Host(rgba.into()),
            format: lumit_media::decode::PixelFormat::Srgb8,
            natural_w: 64,
            natural_h: 64,
            temporal: Vec::new(),
            flow_fields: Vec::new(),
            shutter: Vec::new(),
            source_key: 0,
            source_frame: 0,
            blend: None,
        }
    };
    let mut lp = pixels(job.source_frame);
    lp.shutter = job
        .shutter
        .iter()
        .map(|s| (s.offset, Some(Box::new(pixels(s.source_frame)))))
        .collect();
    let map: HashMap<Uuid, &CompLayerPixels> = [(id, &lp)].into_iter().collect();
    let draws = build_comp_draws(&doc, &comp, 0.5, &map, &mut vec![comp.id]);
    let DrawSource::Pixels { rgba, .. } = &draws[0].source else {
        panic!("a footage layer draws pixels");
    };
    assert_eq!(
        rgba[(32 * 64 + 55) * 4 + 3],
        0,
        "past the reference frame's mesh nothing is drawn"
    );
}
