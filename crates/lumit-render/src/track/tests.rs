use super::*;
use lumit_core::anim::Property;
use lumit_core::model::{
    BlendMode, Composition, LinearColour, ProjectItem, Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::sync::Mutex;

mod point_track;

const W: usize = 400;
const H: usize = 300;
const FRAMES: usize = 24;
const FPS: f64 = 24.0;
const FOCAL: f64 = 320.0;
const NEAR_Z: f64 = 700.0;
const FAR_Z: f64 = 1300.0;
const PATCH: f64 = 260.0;

fn hash2(ix: i64, iy: i64) -> f64 {
    let mut h = (ix as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (iy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    ((h >> 11) as f64) / ((1u64 << 53) as f64)
}

fn noise(x: f64, y: f64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let a = hash2(ix, iy);
    let b = hash2(ix + 1, iy);
    let c = hash2(ix, iy + 1);
    let d = hash2(ix + 1, iy + 1);
    let top = a + (b - a) * sx;
    let bot = c + (d - c) * sx;
    top + (bot - top) * sy
}

fn texture(x: f64, y: f64) -> f32 {
    let v = 0.20
        + 0.34 * noise(x / 17.0, y / 17.0)
        + 0.22 * noise(x / 7.0, y / 7.0)
        + 0.14 * noise(x / 3.0, y / 3.0);
    v.clamp(0.0, 1.0) as f32
}

fn mul3(a: Mat3, b: Mat3) -> Mat3 {
    let mut m = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

fn rotation(rx: f64, ry: f64, rz: f64) -> Mat3 {
    let (sx, cx) = (rx.sin(), rx.cos());
    let (sy, cy) = (ry.sin(), ry.cos());
    let (sz, cz) = (rz.sin(), rz.cos());
    let x = [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]];
    let y = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let z = [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]];
    mul3(mul3(z, y), x)
}

fn truth(n: usize) -> (Mat3, [f64; 3]) {
    let a = n as f64;
    (
        rotation(
            (0.20 * a).to_radians(),
            (0.28 * a).to_radians(),
            (0.32 * a).to_radians(),
        ),
        [-70.0 + 7.0 * a, 25.0 - 2.2 * a, -2.5 * a],
    )
}

struct Shot {
    frames: usize,
    good: usize,
}

impl Shot {
    fn new() -> Self {
        Shot {
            frames: FRAMES,
            good: FRAMES,
        }
    }

    fn render(n: usize) -> Vec<f32> {
        let (r, c) = truth(n);
        let (cx, cy) = (W as f64 / 2.0, H as f64 / 2.0);
        let mut out = vec![0.0f32; W * H];
        for py in 0..H {
            for px in 0..W {
                let d = [px as f64 + 0.5 - cx, py as f64 + 0.5 - cy, FOCAL];
                let dir = [
                    r[0][0] * d[0] + r[1][0] * d[1] + r[2][0] * d[2],
                    r[0][1] * d[0] + r[1][1] * d[1] + r[2][1] * d[2],
                    r[0][2] * d[0] + r[1][2] * d[1] + r[2][2] * d[2],
                ];
                let hit = |z: f64| -> Option<[f64; 2]> {
                    if dir[2].abs() < 1e-9 {
                        return None;
                    }
                    let s = (z - c[2]) / dir[2];
                    (s > 0.0).then(|| [c[0] + s * dir[0], c[1] + s * dir[1]])
                };
                let value = match hit(NEAR_Z) {
                    Some(p)
                        if ((p[0] / PATCH).floor() as i64 + (p[1] / PATCH).floor() as i64)
                            .rem_euclid(2)
                            == 0 =>
                    {
                        let k = FOCAL / NEAR_Z;
                        texture(p[0] * k, p[1] * k)
                    }
                    _ => match hit(FAR_Z) {
                        Some(p) => {
                            let k = FOCAL / FAR_Z;
                            texture(p[0] * k + 613.0, p[1] * k - 271.0)
                        }
                        None => 0.5,
                    },
                };
                out[py * W + px] = value;
            }
        }
        out
    }
}

impl LumaFrames for Shot {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, W as u32, H as u32, FPS)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        if n >= self.frames {
            return None;
        }
        Some(if n < self.good {
            Shot::render(n)
        } else {
            vec![0.5f32; W * H]
        })
    }
}

fn serially() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|held| held.into_inner())
}

fn with_cache(dir: &Path) {
    *TEST_CACHE_DIR.lock().unwrap() = Some(dir.to_path_buf());
    clear();
}

fn fingerprint(tag: &str) -> Fingerprint {
    Fingerprint {
        size: 4096,
        mtime_secs: 0,
        head_tail_hash: tag.into(),
    }
}

fn job(media: Uuid, tag: &str, masks: MaskTrack) -> Job {
    let settings = AnalysisSettings::default();
    Job {
        media,
        key: Some(AnalysisKey::new(&fingerprint(tag), settings, &masks)),
        settings,
        kind: JobKind::Camera,
        masks,
        open: Box::new(|| Some(Box::new(Shot::new()) as Box<dyn LumaFrames>)),
        analyse: true,
        range: None,
        repair: None,
    }
}

type Analysed = Result<(f64, usize, Answer), AnalysisError>;

type AnalysedCamera = Result<(f64, usize, CameraSolve), AnalysisError>;

fn run_here_answer(job: Job, cancel: &AtomicBool) -> (Analysed, Vec<Progress>) {
    let log = Mutex::new(Vec::new());
    let out = analyse(job, cancel, &|step| {
        if let Ok(mut held) = log.lock() {
            held.push(step);
        }
    });
    (out, log.into_inner().unwrap())
}

fn run_here(job: Job, cancel: &AtomicBool) -> (AnalysedCamera, Vec<Progress>) {
    let (out, log) = run_here_answer(job, cancel);
    let camera = out.map(|(fps, frames, answer)| match answer {
        Answer::Camera(solve) => (fps, frames, *solve),
        _ => panic!("this job asked for a camera solve"),
    });
    (camera, log)
}

fn filed(solve: &CameraSolve) -> Answer {
    Answer::Camera(Box::new(solve.clone()))
}

fn project_through_compositor(pose: &CameraPose, p: [f64; 3]) -> [f64; 2] {
    let m = lumit_gpu::composite::camera_matrix(
        W as f32,
        H as f32,
        pose.zoom as f32,
        (
            pose.position.0 as f32,
            pose.position.1 as f32,
            pose.position.2 as f32,
        ),
        (
            pose.rotation_deg.0 as f32,
            pose.rotation_deg.1 as f32,
            pose.rotation_deg.2 as f32,
        ),
    )
    .to_cols_array();
    let v = |row: usize| -> f64 {
        (0..3)
            .map(|k| f64::from(m[k * 4 + row]) * p[k])
            .sum::<f64>()
            + f64::from(m[12 + row])
    };
    let w = v(3);
    [v(0) / w, v(1) / w]
}

fn project_through_solve(pose: &SolvedPose, p: [f64; 3]) -> Option<[f64; 2]> {
    let d = [
        p[0] - pose.position[0],
        p[1] - pose.position[1],
        p[2] - pose.position[2],
    ];
    let v: Vec<f64> = pose
        .rotation
        .iter()
        .map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2])
        .collect();
    (v[2] > 1e-6).then(|| {
        [
            W as f64 / 2.0 + pose.focal_px * v[0] / v[2],
            H as f64 / 2.0 + pose.focal_px * v[1] / v[2],
        ]
    })
}

fn secs(n: i64, d: i64) -> CompTime {
    CompTime(Rational::new(n, d).unwrap())
}

fn layer(name: &str, kind: LayerKind, out: CompTime) -> Layer {
    Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: name.into(),
        kind,
        in_point: secs(0, 1),
        out_point: out,
        start_offset: secs(0, 1),
        transform: TransformGroup::default(),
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
        blend: BlendMode::Normal,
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

fn linked_document(media: Uuid) -> (Document, Composition) {
    let mut footage = layer(
        "shot",
        LayerKind::Footage { item: media },
        secs(FRAMES as i64, FPS as i64),
    );
    footage.effects.push(
        lumit_core::fx::builtins::instantiate(CAMERA_TRACK).expect("the effect is registered"),
    );
    let mut camera = layer(
        "Camera 1",
        LayerKind::Camera {
            zoom: Property::fixed(999.0),
            solve_link: Some(footage.id),
            correction_base: None,
            options: Default::default(),
        },
        secs(20, 1),
    );
    let base = lumit_core::model::stored_camera_pose_lt(&camera, 0.0);
    if let LayerKind::Camera {
        correction_base, ..
    } = &mut camera.kind
    {
        *correction_base = base.map(Box::new);
    }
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
        name: "main".into(),
        width: W as u32,
        height: H as u32,
        frame_rate: FrameRate::new(FPS as u32, 1).unwrap(),
        duration: Duration(Rational::new(FRAMES as i64, FPS as i64).unwrap()),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers: vec![camera, footage],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Footage(lumit_core::model::FootageItem {
            sequence: None,
            id: media,
            name: "shot.mov".into(),
            media: lumit_core::model::MediaRef {
                relative_path: "shot.mov".into(),
                absolute_path: String::new(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    (doc, comp)
}

fn online(doc: &mut Document, media: Uuid, tag: &str) {
    for item in &mut doc.items {
        if let ProjectItem::Footage(f) = item {
            if f.id == media {
                f.media.absolute_path = "shot.mov".into();
                f.media.fingerprint = Some(fingerprint(tag));
            }
        }
    }
}

fn written_solve() -> CameraSolve {
    let poses = (0..FRAMES as i64)
        .map(|n| SolvedPose {
            frame: n,
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            position: [n as f64 * 3.0, 0.0, -FAR_Z],
            segment: 0,
            focal_px: FOCAL,
            mean_reprojection_px: 0.0,
            source: lumit_track::solve::PoseSource::Keyframe,
        })
        .collect();
    CameraSolve {
        poses,
        segments: vec![lumit_track::solve::SolveSegment {
            first_frame: 0,
            last_frame: FRAMES as i64 - 1,
            focal_px: FOCAL,
            ramp: false,
        }],
        points: vec![lumit_track::solve::ScenePoint {
            track: 0,
            position: [0.0, 0.0, 0.0],
            frames: [0, FRAMES as i64 - 1],
        }],
        keyframes: vec![0, FRAMES as i64 - 1],
        mean_reprojection_px: 0.0,
        notes: Vec::new(),
    }
}

fn probes(media: Uuid) -> HashMap<Uuid, crate::source::SourceProbe> {
    let mut map = HashMap::new();
    map.insert(
        media,
        crate::source::SourceProbe::Video {
            fps: FPS,
            width: W as u32,
            height: H as u32,
            frames: FRAMES,
            audio: false,
        },
    );
    map
}

mod baked_scatter;
mod crossing;
mod cut_rows;
mod repaired;
mod shots;
mod two_shots;
