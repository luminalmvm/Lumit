use super::*;
use lumit_core::roto::{RotoStroke as DocStroke, RotoStrokeKind};

/// The shot: a 96×72 frame, spatially smooth texture, a bright disc that moves
/// four pixels a frame. Smooth texture on purpose — γ prices *every* colour
/// step, so per-pixel noise would make the walk crawl (docs/impl/roto.md §12).
struct Disc {
    frames: usize,
    width: u32,
    height: u32,
}

const W: u32 = 96;
const H: u32 = 72;
const R: f32 = 14.0;

impl Disc {
    fn new(frames: usize) -> Self {
        Disc {
            frames,
            width: W,
            height: H,
        }
    }

    fn centre(n: i64) -> (f32, f32) {
        (24.0 + 4.0 * n as f32, 36.0)
    }

    fn truth(n: i64) -> Vec<bool> {
        let (cx, cy) = Self::centre(n);
        (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                dx * dx + dy * dy <= R * R
            })
            .collect()
    }
}

impl RotoFrames for Disc {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.width, self.height, 24.0)
    }

    fn rgba(&mut self, n: usize) -> Option<Vec<u8>> {
        if n >= self.frames {
            return None;
        }
        let inside = Disc::truth(n as i64);
        let mut out = Vec::with_capacity((W * H * 4) as usize);
        for y in 0..H {
            for x in 0..W {
                // A slow ramp both ways: texture the flow can lock on to, with
                // no step anywhere for the geodesic walk to trip over.
                let ground = 40 + ((x / 8 + y / 8) % 3) as u8 * 6;
                let (r, g, b) = if inside[(y * W + x) as usize] {
                    (235u8, 225u8, 210u8)
                } else {
                    (ground, ground + 4, ground + 8)
                };
                out.extend_from_slice(&[r, g, b, 255]);
            }
        }
        Some(out)
    }
}

fn stroke(frame: i64, kind: RotoStrokeKind, from: (f32, f32), to: (f32, f32)) -> DocStroke {
    DocStroke {
        id: uuid::Uuid::now_v7(),
        points: vec![from, to],
        radius: 2.0,
        kind,
        frame,
    }
}

fn block_at(base: i64) -> RotoBlock {
    let (cx, cy) = Disc::centre(base);
    RotoBlock {
        base_frame: Some(base),
        strokes: vec![stroke(
            base,
            RotoStrokeKind::Foreground,
            (cx - 6.0, cy),
            (cx + 6.0, cy),
        )],
        prompts: Vec::new(),
    }
}

fn prompted_at(base: i64) -> (RotoBlock, RotoSettings) {
    let (cx, cy) = Disc::centre(base);
    (
        RotoBlock {
            base_frame: Some(base),
            strokes: Vec::new(),
            prompts: vec![lumit_core::roto::RotoPrompt {
                id: uuid::Uuid::now_v7(),
                frame: base,
                points: vec![(cx, cy)],
                labels: vec![1],
            }],
        },
        RotoSettings {
            seed: lumit_core::fx::effects::roto_brush::SEED_SEGMENT,
            identity: [3; 32],
            ..RotoSettings::default()
        },
    )
}

/// A model the test wrote down: it answers with the analytic disc of whichever
/// frame the tap landed on, so every claim about the seeding is an assertion
/// rather than a reading of somebody's weights.
///
/// It is deliberately soft at the rim, because a real model is: the band
/// between the two thresholds is what [`lumit_roto::warp::mask_seeds`] declines to
/// seed and what the solve then decides from the frame's own colours.
struct FakeModel {
    asked: std::sync::Arc<std::sync::Mutex<Vec<(f32, f32)>>>,
    reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl RotoModel for FakeModel {
    fn embed(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<(), RotoFailure> {
        assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
        self.reads.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn mask(&mut self, points: &[(f32, f32)], labels: &[u8]) -> Result<Vec<f32>, RotoFailure> {
        if let Ok(mut held) = self.asked.lock() {
            held.extend_from_slice(points);
        }
        let positive = points
            .iter()
            .zip(labels)
            .find(|(_, label)| **label == 1)
            .map(|(point, _)| *point)
            .ok_or(RotoFailure::ModelFailed)?;
        let frame = ((positive.0 - 24.0) / 4.0).round() as i64;
        let (cx, cy) = Disc::centre(frame);
        Ok((0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let away = (dx * dx + dy * dy).sqrt();
                (1.0 - (away - (R - 1.0)) / 2.0).clamp(0.0, 1.0)
            })
            .collect())
    }

    fn made_with(&self) -> String {
        "Test; sam2-written-down; 03; ONNX Runtime 0".into()
    }
}

fn job(block: RotoBlock, frames: usize) -> RotoJob {
    RotoJob {
        instance: uuid::Uuid::now_v7(),
        key: None,
        settings: RotoSettings::default(),
        block,
        open: Box::new(move || Some(Box::new(Disc::new(frames)) as Box<dyn RotoFrames>)),
        // Nothing seeded by its strokes ever opens one, so the default refuses:
        // a test that reaches for a model without saying so fails loudly.
        model: Box::new(|| Err(RotoFailure::ModelMissing)),
        propagate: true,
        stop_after: None,
        range: None,
    }
}

fn iou(run: &RotoRun, frame: i64) -> f64 {
    let truth = Disc::truth(frame);
    let plane = run.matte(frame).expect("a matte for this frame");
    let (mut inter, mut union) = (0usize, 0usize);
    for (i, &t) in truth.iter().enumerate() {
        let got = plane.get(i).copied().unwrap_or(0) > 127;
        if t && got {
            inter += 1;
        }
        if t || got {
            union += 1;
        }
    }
    inter as f64 / union.max(1) as f64
}

/// Tests share one process-wide cache override and one running slot, so they
/// take a lock rather than racing each other — `crate::track`'s arrangement.
fn serially() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn the_base_frame_is_cut_from_a_prompt_when_the_seed_row_asks() {
    let _guard = serially();
    set_test_cache_dir(None);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let (block, settings) = prompted_at(0);
    let mut j = job(block, 1);
    j.settings = settings;
    j.model = {
        let (asked, reads) = (asked.clone(), reads.clone());
        Box::new(move || Ok(Box::new(FakeModel { asked, reads }) as Box<dyn RotoModel>))
    };
    let (run, cancelled) = propagate(j, &never(), &|_| {}).expect("a run");

    assert!(!cancelled);
    assert!(iou(&run, 0) >= 0.95, "prompted base IoU {}", iou(&run, 0));
    assert_eq!(
        asked.lock().expect("the taps").as_slice(),
        &[Disc::centre(0)],
        "the tap reached the model in source pixels"
    );
    assert_eq!(
        reads.load(Ordering::Relaxed),
        1,
        "the encoder read the frame more than once"
    );
    assert!(
        run.made_with.starts_with("Test; sam2-written-down;"),
        "the record does not say what seeded it: {}",
        run.made_with
    );

    let (block, settings) = prompted_at(0);
    let mut j = job(block, 1);
    j.settings = settings;
    assert_eq!(
        propagate(j, &never(), &|_| {}).unwrap_err(),
        RotoFailure::ModelMissing
    );

    let (prompted, _) = prompted_at(0);
    let mut block = block_at(0);
    block.prompts = prompted.prompts;
    let (run, _) = propagate(job(block, 1), &never(), &|_| {}).expect("a run");
    assert!(
        run.made_with.is_empty(),
        "nothing seeded it but the strokes"
    );
    assert!(iou(&run, 0) >= 0.95, "stroked base IoU {}", iou(&run, 0));
}

#[test]
fn the_matte_is_carried_both_ways_from_the_base() {
    let _guard = serially();
    set_test_cache_dir(None);
    let frames = 9;
    let (run, _) = propagate(job(block_at(4), frames), &never(), &|_| {}).expect("a run");
    assert_eq!((run.first_frame, run.last_frame), (0, 8));
    for f in 0..frames as i64 {
        let got = iou(&run, f);
        assert!(got >= 0.85, "frame {f} IoU {got}");
    }
}

#[test]
fn the_sidecar_round_trips_and_refuses_what_it_cannot_vouch_for() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));

    let fingerprint = lumit_core::model::Fingerprint {
        size: 512,
        head_tail_hash: "roto-sidecar".into(),
        mtime_secs: 0,
    };
    let block = block_at(0);
    let key = RotoKey::new(&fingerprint, &block, RotoSettings::default());
    let mut j = job(block.clone(), 4);
    j.key = Some(key);
    let (run, _) = propagate(j, &never(), &|_| {}).expect("a run");
    let bytes = encode(key, &run).expect("encodes");

    let back = decode(&bytes, Some(key)).expect("decodes");
    assert_eq!(back.frames, run.records);

    let other = RotoKey::new(&fingerprint, &block_at(1), RotoSettings::default());
    assert!(decode(&bytes, Some(other)).is_none());

    let mut newer = bytes.clone();
    newer[7] = FORMAT_VERSION.saturating_add(1) as u8;
    assert!(decode(&newer, Some(key)).is_none());

    let mut alien = bytes.clone();
    alien[0] = b'X';
    assert!(decode(&alien, Some(key)).is_none());

    write_sidecar(dir.path(), key, &run);
    let path = dir.path().join(key.file_name());
    assert!(path.exists());
    assert!(!lendable(dir.path(), key, (run.width, run.height)).is_empty());
    assert!(lendable(dir.path(), key, (run.width * 2, run.height)).is_empty());
    std::fs::remove_file(&path).expect("removes");
    assert!(read_sidecar(dir.path(), key).is_none());
    let mut again = job(block, 4);
    again.key = Some(key);
    let (rebuilt, _) = propagate(again, &never(), &|_| {}).expect("a run");
    assert_eq!(
        encode(key, &rebuilt).expect("encodes"),
        bytes,
        "a rebuild is byte-identical to the file it replaces"
    );
}

#[test]
fn a_sidecar_whose_numbers_do_not_hold_together_is_refused() {
    fn framed(edit: impl FnOnce(&mut Record)) -> Vec<u8> {
        let boxed = vec![7_u8; 4];
        let mut record = Record {
            key: [0_u8; 32],
            width: 8,
            height: 8,
            fps: 25.0,
            clip_frames: 4,
            made_with: String::new(),
            frames: vec![FrameRecord {
                frame: 0,
                chain: [1_u8; 32],
                bbox: [0, 0, 2, 2],
                lz4: lz4_flex::compress_prepend_size(&boxed),
            }],
        };
        edit(&mut record);
        let body = bincode::serialize(&record).expect("serialises");
        crate::sidecar::frame(MAGIC, FORMAT_VERSION, &body)
    }

    assert!(
        decode(&framed(|_| {}), None).is_some(),
        "the fixture decodes"
    );

    for (what, edit) in [
        (
            "zero width",
            (|r: &mut Record| r.width = 0) as fn(&mut Record),
        ),
        ("zero height", |r: &mut Record| r.height = 0),
        ("an absurd width", |r: &mut Record| r.width = u32::MAX),
        ("an absurd height", |r: &mut Record| r.height = u32::MAX),
    ] {
        assert!(
            decode(&framed(edit), None).is_none(),
            "{what} must be refused"
        );
    }

    for (what, edit) in [
        (
            "a NaN rate",
            (|r: &mut Record| r.fps = f64::NAN) as fn(&mut Record),
        ),
        ("an infinite rate", |r: &mut Record| r.fps = f64::INFINITY),
        ("a zero rate", |r: &mut Record| r.fps = 0.0),
        ("a negative rate", |r: &mut Record| r.fps = -25.0),
    ] {
        assert!(
            decode(&framed(edit), None).is_none(),
            "{what} must be refused"
        );
    }

    for (what, edit) in [
        (
            "a box past the right edge",
            (|r: &mut Record| {
                if let Some(f) = r.frames.first_mut() {
                    f.bbox = [7, 0, 2, 2];
                }
            }) as fn(&mut Record),
        ),
        ("a box past the bottom", |r: &mut Record| {
            if let Some(f) = r.frames.first_mut() {
                f.bbox = [0, 7, 2, 2];
            }
        }),
        ("a box whose origin overflows", |r: &mut Record| {
            if let Some(f) = r.frames.first_mut() {
                f.bbox = [u32::MAX, 0, 2, 2];
            }
        }),
    ] {
        assert!(
            decode(&framed(edit), None).is_none(),
            "{what} must be refused"
        );
    }

    let lying = framed(|r| {
        if let Some(f) = r.frames.first_mut() {
            if let Some(head) = f.lz4.get_mut(..4) {
                head.copy_from_slice(&u32::MAX.to_le_bytes());
            }
        }
    });
    assert!(
        decode(&lying, None).is_none(),
        "an LZ4 payload claiming more than its box holds must be refused"
    );

    let stowaway = framed(|r| {
        if let Some(f) = r.frames.first_mut() {
            f.bbox = [0, 0, 0, 0];
        }
    });
    assert!(
        decode(&stowaway, None).is_none(),
        "an empty box with a payload must be refused"
    );

    let unsorted = framed(|r| {
        let Some(first) = r.frames.first().cloned() else {
            return;
        };
        r.frames.push(FrameRecord { frame: -1, ..first });
    });
    assert!(
        decode(&unsorted, None).is_none(),
        "records out of frame order must be refused"
    );
}

#[test]
fn a_long_run_that_fills_the_frame_is_read_back() {
    let (width, height, count) = (1_920_u32, 1_080_u32, 2_100_i64);
    let lz4 = lz4_flex::compress_prepend_size(&vec![255_u8; 1_920 * 1_080]);
    let run = record_to_run(Record {
        key: [0_u8; 32],
        width,
        height,
        fps: 60.0,
        clip_frames: 2_100,
        made_with: String::new(),
        frames: (0..count)
            .map(|frame| FrameRecord {
                frame,
                chain: [1_u8; 32],
                bbox: [0, 0, width, height],
                lz4: lz4.clone(),
            })
            .collect(),
    })
    .expect("a run");
    let key = RotoKey {
        media: [0_u8; 16],
        run: [0_u8; 16],
        rendered: None,
    };
    let bytes = encode(key, &run).expect("encodes");
    let back = decode(&bytes, None).expect("a run Lumit wrote is one it reads");
    assert_eq!(back.frames.len(), 2_100);
}

#[test]
fn a_cancel_keeps_the_prefix_it_finished() {
    let _guard = serially();
    set_test_cache_dir(None);
    // Raised from the start: the base frame is solved before the loop reads the
    // flag, so the run keeps exactly that one frame and stops.
    let flag = AtomicBool::new(true);
    let (run, cancelled) = propagate(job(block_at(2), 8), &flag, &|_| {}).expect("a run");
    assert!(cancelled);
    assert_eq!((run.first_frame, run.last_frame), (2, 2));
    assert!(run.matte(2).is_some(), "the finished frame was kept");
    assert!(run.matte(3).is_none(), "nothing was invented past it");
    assert!(run.is_partial());
    let instance = Uuid::now_v7();
    finish(instance, Some(Progress::Done), true);
    cancel(instance);
    assert_eq!(progress(instance), Some(Progress::Done));
    clear();
}

#[test]
fn a_propagate_resumes_from_its_own_partial_run() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));

    let fingerprint = lumit_core::model::Fingerprint {
        size: 2048,
        head_tail_hash: "roto-resume".into(),
        mtime_secs: 0,
    };
    let frames = 6;
    let block = block_at(0);
    let key = RotoKey::new(&fingerprint, &block, RotoSettings::default());
    let instance = uuid::Uuid::now_v7();

    let mut solo = job(block.clone(), frames);
    solo.instance = instance;
    solo.key = Some(key);
    solo.stop_after = Some(0);
    run(solo, &never());
    let partial = propagated(instance).expect("the solo run is in the store");
    assert_eq!((partial.first_frame, partial.last_frame), (0, 0));

    let mut counted = job(block.clone(), frames);
    counted.key = Some(key);
    let last = std::sync::Mutex::new(Progress::Queued);
    let (_, _) = propagate(counted, &never(), &|p| {
        if let Ok(mut held) = last.lock() {
            *held = p;
        }
    })
    .expect("a run");
    let Progress::Solving { reused, .. } = last.into_inner().expect("the reporter never panicked")
    else {
        panic!("the run never reported progress");
    };
    assert_eq!(reused, 1, "the solo base was lent, not re-solved");

    let mut full = job(block, frames);
    full.instance = instance;
    full.key = Some(key);
    run(full, &never());
    let whole = propagated(instance).expect("the resumed run replaced it");
    assert_eq!(
        (whole.first_frame, whole.last_frame),
        (0, frames as i64 - 1),
        "the partial run resumed to the whole clip instead of answering Done"
    );
    assert_eq!(
        whole.matte(0).expect("the base")[..],
        partial.matte(0).expect("the solo base")[..],
        "the lent base is byte-identical to the one the solo filed"
    );
}

#[test]
fn two_layers_of_one_clip_keep_each_others_mattes() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let fingerprint = lumit_core::model::Fingerprint {
        size: 1024,
        head_tail_hash: "roto-halves".into(),
        mtime_secs: 0,
    };
    let block = block_at(2);
    let key = RotoKey::new(&fingerprint, &block, RotoSettings::default());
    for range in [(0, 3), (3, 5)] {
        let mut half = job(block.clone(), 9);
        (half.key, half.range) = (Some(key), Some(range));
        run(half, &never());
    }
    let kept = read_sidecar(dir.path(), key).expect("the file both halves share");
    assert_eq!((kept.first_frame, kept.last_frame), (0, 5));
}

/// One comp of one footage layer wearing one Roto brush carrying `block`, at
/// the media's own rate, so comp frame n is source frame n and the assertions
/// above can talk about one number. Shared by the two tests below, which ask
/// the same question of a stroke edit and of a prompt edit.
fn a_document(
    block: RotoBlock,
    seed: u32,
) -> (
    std::sync::Arc<lumit_core::model::Document>,
    lumit_core::model::Composition,
    uuid::Uuid,
) {
    use lumit_core::model::{
        Composition, Document, FootageItem, Layer, LayerKind, LinearColour, MediaRef, ProjectItem,
        Switches, TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};

    {
        let item = uuid::Uuid::from_u128(7);
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Footage(FootageItem {
            sequence: None,
            id: item,
            name: "clip.mp4".into(),
            media: MediaRef {
                relative_path: "clip.mp4".into(),
                absolute_path: "/media/clip.mp4".into(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
        let mut brush =
            lumit_core::fx::builtins::instantiate("roto_brush").expect("roto brush is a built-in");
        brush.id = uuid::Uuid::from_u128(9);
        brush.roto = Some(block);
        if let Some(row) = brush.params.iter_mut().find(|p| p.id == "seed") {
            row.value = lumit_core::model::EffectValue::Choice(seed);
        }
        let mut layer = Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: uuid::Uuid::from_u128(8),
            name: "clip".into(),
            kind: LayerKind::Footage { item },
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(4, 1).expect("a duration")),
            start_offset: CompTime(Rational::ZERO),
            transform: TransformGroup::default(),
            matte: None,
            parent: None,
            label: 0,
            volume_db: lumit_core::anim::Property::zero(),
            pan: lumit_core::anim::Property::zero(),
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
        };
        layer.effects = vec![brush];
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
            id: uuid::Uuid::from_u128(6),
            name: "Scene".into(),
            width: 64,
            height: 64,
            frame_rate: FrameRate::new(30, 1).expect("a rate"),
            duration: Duration(Rational::new(4, 1).expect("a duration")),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        (std::sync::Arc::new(doc), comp, item)
    }
}

#[test]
fn a_copied_layer_and_an_imported_comp_bring_their_mattes() {
    use lumit_core::model::ProjectItem;
    use lumit_core::ops::Op;
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let block = block_at(0);
    let (doc, comp, _) = a_document(block.clone(), 0);
    let mut doc = (*doc).clone();
    let print = lumit_core::model::Fingerprint {
        size: 4096,
        head_tail_hash: "roto-copied".into(),
        mtime_secs: 0,
    };
    for item in &mut doc.items {
        if let ProjectItem::Footage(footage) = item {
            footage.media.fingerprint = Some(print.clone());
        }
    }
    let mut made = job(block, 1);
    made.key = warm_jobs(&doc).first().and_then(|job| job.key);
    run(made, &never());

    let copy = |doc: &mut Document| {
        let mut layer = comp.layers[0].clone();
        layer.id = uuid::Uuid::now_v7();
        layer.effects[0].id = uuid::Uuid::now_v7();
        let mut comp = comp.clone();
        comp.id = uuid::Uuid::now_v7();
        comp.layers = vec![layer.clone()];
        doc.items
            .push(ProjectItem::Composition(comp.clone().into()));
        (comp, layer)
    };
    let (_, layer) = copy(&mut doc);
    let (imported, inside) = copy(&mut doc);
    let op = Op::Batch {
        ops: vec![
            Op::AddLayer {
                comp: comp.id,
                index: 0,
                layer: Box::new(layer.clone()),
            },
            Op::AddItem {
                index: 0,
                item: Box::new(ProjectItem::Composition(imported.into())),
            },
        ],
    };
    let ids = crate::sent::introduced(&op);
    let busy = uuid::Uuid::now_v7();
    if let Ok(mut held) = jobs().lock() {
        held.running = Some((busy, Default::default()));
    }
    let mut looked = job(block_at(1), 2);
    (looked.instance, looked.propagate) = (busy, false);
    run(looked, &never());
    let kept = jobs().lock().ok().and_then(|mut held| held.running.take());
    assert!(kept.is_some(), "a look in the cache frees nobody's slot");
    assert!(crate::sent::read(&doc, &ids));
    for layer in [&layer, &inside] {
        let run = propagated(layer.effects[0].id).expect("its matte came with it");
        assert_eq!((run.first_frame, run.last_frame), (0, 0));
    }
    assert!(crate::sent::introduced(&op).is_empty(), "read once");
    set_test_cache_dir(None);
}

#[test]
fn a_copied_precomp_layer_keeps_its_matte() {
    use lumit_core::model::{Composition, LayerKind, ProjectItem};
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let (doc, mut comp, _) = a_document(block_at(0), 0);
    let mut doc = (*doc).clone();
    comp.layers[0].kind = LayerKind::Precomp {
        comp: uuid::Uuid::now_v7(),
    };
    comp.layers[0].effects[0].id = uuid::Uuid::now_v7();
    let of = |doc: &mut Document, comp: &Composition| {
        doc.items = vec![ProjectItem::Composition(comp.clone().into())];
        warm_jobs(doc).remove(0)
    };
    let mut made = job(block_at(0), 1);
    let first = of(&mut doc, &comp);
    (made.instance, made.key) = (first.instance, first.key);
    run(made, &never());

    comp.layers[0].effects[0].id = uuid::Uuid::now_v7();
    let copy = of(&mut doc, &comp);
    let (id, key) = (copy.instance, copy.key.expect("a name"));
    run(copy, &never());
    assert!(propagated(id).is_some(), "its matte came with it");
    assert!(read_sidecar(dir.path(), key).is_some(), "and is its own");
    set_test_cache_dir(None);
}

fn block_of(strokes: Vec<DocStroke>, prompts: Vec<lumit_core::roto::RotoPrompt>) -> RotoBlock {
    RotoBlock {
        base_frame: Some(0),
        strokes,
        prompts,
    }
}

fn renames_from(before: RotoBlock, after: RotoBlock, edited: usize) {
    let _guard = serially();
    let (doc_a, comp_a, item) = a_document(before, 0);
    let (doc_b, comp_b, _) = a_document(after, 0);

    let mut probes = std::collections::HashMap::new();
    probes.insert(
        item,
        crate::source::SourceProbe::Video {
            fps: 30.0,
            width: 64,
            height: 64,
            frames: 120,
            audio: false,
        },
    );
    let quality = crate::plan::Quality::default();
    let key = |doc: &std::sync::Arc<lumit_core::model::Document>,
               comp: &lumit_core::model::Composition,
               frame: usize| {
        crate::cache::frame_key(doc, comp, frame, quality, &probes).expect("a named frame")
    };

    for frame in 0..edited {
        assert_eq!(
            key(&doc_a, &comp_a, frame),
            key(&doc_b, &comp_b, frame),
            "frame {frame} was renamed by a correction it cannot depend on"
        );
    }
    for frame in edited..edited + 10 {
        assert_ne!(
            key(&doc_a, &comp_a, frame),
            key(&doc_b, &comp_b, frame),
            "frame {frame} kept its name across a correction that changes it"
        );
    }
}

/// §10 item 7's other half, and the whole point of the chain hash: **a stroke
/// edit renames exactly the frames it invalidated**, through the real frame key
/// the disk cache files pictures under.
///
/// Without this, a corrected shot would serve back the frames it banked before
/// the correction - a wrong picture with a right name, which is the one failure
/// a content-addressed cache exists to make impossible.
#[test]
fn a_correction_renames_exactly_the_frames_it_spoiled() {
    let base = stroke(0, RotoStrokeKind::Foreground, (10.0, 10.0), (20.0, 10.0));
    renames_from(
        block_of(vec![base.clone()], Vec::new()),
        block_of(
            vec![
                base,
                stroke(10, RotoStrokeKind::Foreground, (30.0, 30.0), (40.0, 30.0)),
            ],
            Vec::new(),
        ),
        10,
    );
}

/// **A propagation landing renames the frames it cuts**, for a brush seeded by
/// its strokes as much as for one seeded by a model.
///
/// Nothing in the document moves when a run is published, so without the
/// store's own turn in the key every frame looked at before Propagate, or while
/// it ran, would be served back with no matte for as long as the cache held it.
#[test]
fn a_landed_propagation_renames_the_frames_it_cuts() {
    let _guard = serially();
    clear();
    let block = block_of(
        vec![stroke(
            0,
            RotoStrokeKind::Foreground,
            (10.0, 10.0),
            (20.0, 10.0),
        )],
        Vec::new(),
    );
    let (doc, comp, item) = a_document(block, 0);
    let mut probes = std::collections::HashMap::new();
    probes.insert(
        item,
        crate::source::SourceProbe::Video {
            fps: 30.0,
            width: 64,
            height: 64,
            frames: 120,
            audio: false,
        },
    );
    let quality = crate::plan::Quality::default();
    let key = || crate::cache::frame_key(&doc, &comp, 0, quality, &probes).expect("a named frame");

    let before = key();
    let run =
        run_from_planes(64, 64, 30.0, 120, &[(0, [5; 32], vec![255; 64 * 64])]).expect("a run");
    publish(uuid::Uuid::from_u128(9), run);
    assert_ne!(
        before,
        key(),
        "the frame kept its name across a propagation"
    );

    clear();
    assert_eq!(
        before,
        key(),
        "dropping the run did not name the frame back"
    );
}

#[test]
fn closing_a_project_leaves_the_mattes_another_is_still_reading() {
    let _guard = serially();
    clear();
    let (doc, _, _) = a_document(block_of(Vec::new(), Vec::new()), 0);
    let brushes = [uuid::Uuid::from_u128(9), uuid::Uuid::now_v7()];
    let reading = brushes.map(|brush| {
        let run = run_from_planes(64, 64, 30.0, 1, &[(0, [1; 32], vec![255; 64 * 64])]);
        publish(brush, run.expect("a run"));
        jobs().lock().expect("the jobs").warming.register(brush)
    });
    forget(&owned_ids(&doc));
    assert!(propagated(brushes[0]).is_none() && reading[0].load(Ordering::Relaxed));
    assert!(propagated(brushes[1]).is_some() && !reading[1].load(Ordering::Relaxed));
    clear();
}
