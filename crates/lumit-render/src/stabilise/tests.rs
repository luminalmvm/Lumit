use super::*;
use lumit_core::stabilise::frame::{Edges, Framing};
use lumit_core::stabilise::motion::apply;
use lumit_core::stabilise::path::Model;
use lumit_core::stabilise::plan::{build, PlanRows, Smoothness};

struct Shaken {
    frames: usize,
    w: u32,
    h: u32,
    /// Per frame: the picture's slide in x and y and its turn in radians about
    /// the centre, as the frame shows it.
    shake: Vec<[f64; 3]>,
}

fn hash(i: u32) -> f64 {
    let mut z = u64::from(i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (z >> 11) as f64 / (1u64 << 53) as f64
}

impl Shaken {
    fn scene(x: f64, y: f64) -> f32 {
        let mut v = 0.3 + 0.2 * (x / 400.0) + 0.1 * (y / 300.0);
        for i in 0..90u32 {
            let (bx, by) = (hash(3 * i) * 520.0 - 40.0, hash(3 * i + 1) * 400.0 - 40.0);
            let r = 3.0 + hash(3 * i + 2) * 9.0;
            let d2 = (x - bx).powi(2) + (y - by).powi(2);
            v += 0.35 * (if i % 2 == 0 { 1.0 } else { -1.0 }) * (-d2 / (r * r)).exp();
        }
        v.clamp(0.0, 1.0) as f32
    }

    fn source_of(&self, n: usize, p: [f64; 2]) -> [f64; 2] {
        let [dx, dy, a] = self.shake[n];
        let (cx, cy) = (f64::from(self.w) / 2.0, f64::from(self.h) / 2.0);
        // The frame shows the scene slid by (dx, dy) and turned by a: pixel p
        // shows the scene point that slide and turn took to p.
        let (qx, qy) = (p[0] - cx - dx, p[1] - cy - dy);
        let (c, s) = (a.cos(), a.sin());
        [cx + c * qx + s * qy, cy - s * qx + c * qy]
    }

    fn truth(&self, n: usize, p: [f64; 2]) -> [f64; 2] {
        let scene = self.source_of(0, p);
        let [dx, dy, a] = self.shake[n];
        let (cx, cy) = (f64::from(self.w) / 2.0, f64::from(self.h) / 2.0);
        let (qx, qy) = (scene[0] - cx, scene[1] - cy);
        let (c, s) = (a.cos(), a.sin());
        [cx + c * qx - s * qy + dx, cy + s * qx + c * qy + dy]
    }
}

impl LumaFrames for Shaken {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.w, self.h, 30.0)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        let mut out = Vec::with_capacity((self.w * self.h) as usize);
        for y in 0..self.h {
            for x in 0..self.w {
                let s = self.source_of(n, [f64::from(x) + 0.5, f64::from(y) + 0.5]);
                out.push(Self::scene(s[0], s[1]));
            }
        }
        (n < self.frames).then_some(out)
    }
}

fn shaken(frames: usize) -> Shaken {
    let shake = (0..frames)
        .map(|n| {
            let t = n as f64;
            [
                6.0 * (t * 0.9).sin() + 3.0 * (t * 2.3).cos(),
                4.0 * (t * 1.3).cos() - 2.0 * (t * 3.1).sin(),
                0.01 * (t * 0.7).sin(),
            ]
        })
        .collect();
    Shaken {
        frames,
        w: 480,
        h: 320,
        shake,
    }
}

fn job(frames: usize) -> (Job, Shaken) {
    let clip = shaken(frames);
    let copy = Shaken {
        frames,
        w: clip.w,
        h: clip.h,
        shake: clip.shake.clone(),
    };
    let job = Job {
        effect: Uuid::nil(),
        source: Uuid::nil(),
        key: [0; 32],
        on_disk: false,
        settings: AnalysisSettings::default(),
        masks: MaskTrack::default(),
        open: Box::new(move || Some(Box::new(copy) as Box<dyn LumaFrames>)),
        fresh: true,
        reads: Reads::Whole,
        family: [0; 32],
        rate: None,
        rate_scale: 1.0,
    };
    (job, clip)
}

#[test]
fn no_motion_undoes_a_written_down_shake() {
    let (job, clip) = job(40);
    let cancel = Arc::new(AtomicBool::new(false));
    let (found, whole) = analyse(job, &cancel, &|_| {}).unwrap();
    assert!(whole, "every frame was read");
    assert_eq!(found.frames, 40);
    assert!(found.steps.iter().all(|s| s.trusted() && !s.cut));
    for model in [Model::Similarity, Model::Perspective] {
        let rows = PlanRows {
            model,
            lock: Some(0),
            smoothing: Smoothness::Even(0.0),
            keep_scale: false,
            framing: Framing {
                edges: Edges::Show,
                max_scale: 1.5,
                margin: 0.0,
                smooth_more: 1.0,
                fps: 30.0,
            },
            shown: (0, 39),
            dropped: Vec::new(),
        };
        let plan = build(&found, 1, &rows);
        let mut worst = 0.0f64;
        for n in 0..40 {
            for p in [
                [120.0, 80.0],
                [360.0, 80.0],
                [240.0, 160.0],
                [120.0, 240.0],
                [360.0, 240.0],
            ] {
                let got = apply(&plan.maps[n], p).unwrap();
                let want = clip.truth(n, p);
                worst = worst.max((got[0] - want[0]).hypot(got[1] - want[1]));
            }
        }
        assert!(worst < 0.33, "{model:?}: worst {worst} px");
    }
}

#[test]
fn cancel_stops_an_analysis_between_frames() {
    let (job, _) = job(60);
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let result = analyse(job, &cancel, &move |step| {
        if let Progress::Tracking { done, .. } = step {
            if done >= 8 {
                flag.store(true, Ordering::Relaxed);
            }
        }
    });
    assert_eq!(result.err(), Some(AnalysisError::Cancelled));
}

#[test]
fn a_truncated_or_empty_sidecar_is_read_as_none() {
    let (job, _) = job(12);
    let cancel = Arc::new(AtomicBool::new(false));
    let (good, _) = analyse(job, &cancel, &|_| {}).unwrap();
    let dir = std::env::temp_dir().join(format!("lumit-stabilise-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let key = [7u8; 32];
    write_sidecar(&dir, &key, &good);
    assert_eq!(read_sidecar(&dir, &key).as_ref(), Some(&good));
    let mut cut = good.clone();
    cut.steps.truncate(3);
    write_sidecar(&dir, &key, &cut);
    assert!(read_sidecar(&dir, &key).is_none(), "cut short");
    let mut empty = good.clone();
    empty.frames = 0;
    empty.steps.clear();
    empty.runs.clear();
    write_sidecar(&dir, &key, &empty);
    assert!(read_sidecar(&dir, &key).is_none(), "no frames");
    let _ = std::fs::remove_dir_all(&dir);
    let rows = PlanRows {
        model: Model::Perspective,
        lock: Some(5),
        smoothing: Smoothness::Even(0.0),
        keep_scale: false,
        framing: Framing {
            edges: Edges::CropAndScale,
            max_scale: 1.5,
            margin: 0.0,
            smooth_more: 1.0,
            fps: 30.0,
        },
        shown: (0, 0),
        dropped: Vec::new(),
    };
    assert_eq!(build(&empty, 1, &rows).frames, 0);
}

#[test]
fn an_export_waits_for_a_stabilise_read_through_a_graph_a_group_or_a_clip() {
    use crate::build::render_below_at_tests::{comp_with, text_layer};
    use lumit_core::comp_graph::CompGraph;
    use lumit_core::fx::builtins::instantiate;
    use lumit_core::time::Rational;

    let mut doc = Document::new();
    let mut add = |comp: lumit_core::model::Composition| {
        let id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        id
    };
    let steadied = || {
        let mut layer = text_layer(0.0);
        layer.effects = vec![instantiate(MATCH_NAME).unwrap()];
        layer
    };
    let inner = comp_with(10, vec![steadied()]);
    let wanted = (inner.id, inner.layers[0].id);
    let inner = add(inner);

    let mut graph = comp_with(10, Vec::new());
    let wired = CompGraph {
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes: vec![GraphNode::Read {
            id: Uuid::now_v7(),
            item: inner,
            custom_name: None,
        }],
        edges: Vec::new(),
        layout: Vec::new(),
        widths: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    };
    graph.graph = Some(wired.clone());
    let graph = add(graph);
    let mut applied = instantiate("node_graph").unwrap();
    node_graph::bind(&mut applied, graph, &wired);

    let mut on_a_layer = text_layer(0.0);
    on_a_layer.effects = vec![applied.clone()];
    let on_a_layer = add(comp_with(10, vec![on_a_layer]));
    let mut on_a_group = comp_with(10, vec![text_layer(0.0)]);
    on_a_group.groups = vec![lumit_core::group::LayerGroup {
        id: Uuid::now_v7(),
        name: "Group".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: vec![on_a_group.layers[0].id],
        effects: vec![applied],
    }];
    let on_a_group = add(on_a_group);

    let mut hidden = steadied();
    hidden.switches.visible = false;
    let read = hidden.id;
    let mut clip = lumit_core::sequence::Clip::new(
        ClipSource::Solid(Uuid::now_v7()),
        Rational::ZERO,
        Rational::new(1, 1).unwrap(),
        Rational::ZERO,
        Rational::new(1, 1).unwrap(),
    );
    let mut matte = instantiate("set_matte").unwrap();
    for p in &mut matte.params {
        if matches!(p.value, EffectValue::Layer(_)) {
            p.value = EffectValue::Layer(Some(read));
        }
    }
    clip.effects = vec![matte];
    let mut row = text_layer(0.0);
    row.kind = LayerKind::Sequence {
        clips: vec![clip].into(),
    };
    let in_a_clip = add(comp_with(10, vec![row, hidden]));

    for comp in [graph, on_a_layer, on_a_group] {
        assert_eq!(drawn(&doc, Some(comp)), [wanted]);
    }
    assert_eq!(drawn(&doc, Some(in_a_clip)), [(in_a_clip, read)]);
}

#[test]
fn an_export_waits_for_an_analysis_that_is_out_of_date() {
    let (job, _) = job(12);
    let effect = job.effect;
    let cancel = Arc::new(AtomicBool::new(false));
    let (found, _) = analyse(job, &cancel, &|_| {}).unwrap();
    let (old, new) = ([1u8; 32], [2u8; 32]);
    report(effect, Progress::Queued);
    assert!(pending(&[(effect, new)]), "nothing is filed yet");
    analysis::publish(effect, old, Uuid::nil(), found.clone());
    assert!(pending(&[(effect, new)]), "what is filed is out of date");
    analysis::publish(effect, new, Uuid::nil(), found);
    assert!(!pending(&[(effect, new)]));
    analysis::publish(
        effect,
        old,
        Uuid::nil(),
        analysis::filed(effect).unwrap().analysis.as_ref().clone(),
    );
    report(effect, Progress::Failed(AnalysisError::Unreadable));
    assert!(!pending(&[(effect, new)]), "a failed one is not waited for");
    analysis::retain(|id| *id != effect);
}

fn a_steadied_clip() -> (Arc<Document>, Uuid, Uuid) {
    use crate::build::render_below_at_tests::{comp_with, text_layer};
    use lumit_core::model::{FootageItem, MediaRef};

    let item = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "clip.mp4".into(),
        media: MediaRef {
            relative_path: "clip.mp4".into(),
            absolute_path: "/media/clip.mp4".into(),
            fingerprint: Some(Fingerprint {
                size: 1,
                mtime_secs: 0,
                head_tail_hash: "stabilise".into(),
            }),
            extra: Default::default(),
        },
        extra: Default::default(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let mut layer = text_layer(0.0);
    layer.kind = LayerKind::Footage { item };
    layer.effects = vec![lumit_core::fx::builtins::instantiate(MATCH_NAME).unwrap()];
    let effect = layer.effects[0].id;
    let comp = comp_with(10, vec![layer]);
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id, effect)
}

#[test]
fn an_export_stays_steadied_after_its_project_closes() {
    let (doc, comp, effect) = a_steadied_clip();
    let (job, _) = job(12);
    let (found, _) = analyse(job, &Arc::new(AtomicBool::new(false)), &|_| {}).unwrap();
    analysis::publish(effect, [1; 32], Uuid::nil(), found);
    let held = hold_export(&doc, comp, &AtomicBool::new(false));
    forget_document(&doc);
    assert!(analysis::filed(effect).is_some());
    drop(held);
    assert!(analysis::filed(effect).is_none());
}

#[test]
fn an_export_asks_again_for_an_analysis_that_closing_stopped() {
    let (doc, comp, effect) = a_steadied_clip();
    let (hold, held) = std::sync::mpsc::channel::<()>();
    let (mut before, _) = job(1);
    before.effect = Uuid::now_v7();
    before.open = Box::new(move || {
        let _ = held.recv();
        None
    });
    request(before);
    std::thread::scope(|s| {
        let export = s.spawn(|| wait_for(&doc, Some(comp), &|| false));
        let asked = || queue().asked.contains_key(&effect);
        let wait = || {
            while !asked() && !export.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait();
        forget_document(&doc);
        wait();
        assert!(asked());
        drop(hold);
    });
    forget_document(&doc);
}
