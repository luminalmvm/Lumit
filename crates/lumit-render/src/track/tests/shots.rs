use super::*;

#[test]
fn an_analysis_solves_a_shot_and_a_linked_camera_reads_it() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();

    let cancel = AtomicBool::new(false);
    let (out, steps) = run_here(job(media, "solve", MaskTrack::default()), &cancel);
    let (fps, clip_frames, solve) = out.expect("the synthetic shot solves");
    assert_eq!(clip_frames, FRAMES, "the whole clip was followed");

    assert_eq!(
        steps.first(),
        Some(&Progress::Tracking {
            done: 0,
            total: FRAMES
        })
    );
    assert!(steps.contains(&Progress::Tracking {
        done: FRAMES,
        total: FRAMES
    }));
    assert_eq!(steps.last(), Some(&Progress::Solving));

    assert_eq!(solve.poses.len(), FRAMES, "a pose per frame");
    let focal = solve.segments.first().unwrap().focal_px;
    assert!(
        (focal - FOCAL).abs() / FOCAL < 0.08,
        "focal recovered as {focal} against a true {FOCAL}"
    );
    let turn = solve
        .poses
        .iter()
        .map(|p| {
            (0..3)
                .flat_map(|i| (0..3).map(move |j| (i, j)))
                .map(|(i, j)| (p.rotation[i][j] - if i == j { 1.0 } else { 0.0 }).abs())
                .fold(0.0f64, f64::max)
        })
        .fold(0.0f64, f64::max);
    assert!(
        turn > 0.05,
        "the camera barely turned ({turn}), so the Euler extraction is not being tested"
    );

    let solved = Solved::new(fps, FRAMES, solve).expect("the solve has frames");
    assert!(
        !solved.is_partial(),
        "the whole clip was followed, so nothing is partial about it"
    );
    let mut worst = 0.0f64;
    let mut compared = 0usize;
    for pose in &solved.solve.poses {
        let lumit = solved.pose(pose.frame).expect("every frame converts");
        for point in &solved.solve.points {
            let Some(want) = project_through_solve(pose, point.position) else {
                continue;
            };
            let got = project_through_compositor(&lumit, point.position);
            worst = worst.max((got[0] - want[0]).abs().max((got[1] - want[1]).abs()));
            compared += 1;
        }
    }
    assert!(compared > 500, "only {compared} projections were compared");
    assert!(
        worst < 0.05,
        "the compositor and the tracker disagree by {worst} px about where a solved point is"
    );

    publish(media, solved.fps, solved.clip_frames, solved.solve.clone());
    let (doc, comp) = linked_document(media);
    let mut seen: Vec<CameraPose> = Vec::new();
    for n in 0..FRAMES {
        let got = linked_pose(&Arc::new(doc.clone()), &comp, n as f64 / FPS)
            .expect("the comp has a camera");
        assert_eq!(
            got.state,
            lumit_core::track::LinkState::Derived,
            "frame {n} did not resolve through the link"
        );
        assert_eq!(
            Some(got.pose),
            solved.pose(n as i64),
            "frame {n} reads a different pose from the one the store holds"
        );
        seen.push(got.pose);
    }
    assert!(
        seen.windows(2).filter(|w| w[0] != w[1]).count() > FRAMES / 2,
        "the linked camera did not actually move"
    );
    let past = linked_pose(&Arc::new(doc.clone()), &comp, 10.0).unwrap();
    assert_eq!(past.state, lumit_core::track::LinkState::Held);
    assert_eq!(Some(past.pose), solved.pose(solved.last_frame));
    clear();
}

#[test]
fn a_correction_moves_the_frame_key_and_survives_a_second_solve() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let (doc, comp) = linked_document(media);

    let mut nudged = comp.clone();
    {
        let cam = nudged
            .layers
            .iter_mut()
            .find(|l| matches!(l.kind, LayerKind::Camera { .. }))
            .expect("the camera");
        cam.transform.position_x = Property::fixed(50.0);
        cam.transform.rotation_y = Property::fixed(3.0);
    }

    let probed = probes(media);
    let doc = Arc::new(doc);
    let key = |c: &Composition| {
        let stamper = crate::cache::Stamper::new(&doc, &probed, crate::plan::Quality::default());
        lumit_eval::comp_frame_key(&doc, c, 0.0, lumit_eval::Quality::default(), &stamper)
    };
    let pose = |c: &Composition| {
        linked_pose(&doc, c, 0.5)
            .expect("the comp has a camera")
            .pose
    };

    publish(media, FPS, FRAMES, written_solve());
    let plain = pose(&comp);
    let corrected = pose(&nudged);
    assert!((corrected.position.0 - (plain.position.0 + 50.0)).abs() < 1e-9);
    assert!((corrected.rotation_deg.1 - (plain.rotation_deg.1 + 3.0)).abs() < 1e-9);

    assert_ne!(
        key(&comp).expect("a probed comp is keyable"),
        key(&nudged).expect("still keyable"),
        "a correction changes the picture, so it must change the frame's name"
    );

    let mut again = written_solve();
    for solved in &mut again.poses {
        solved.position[1] += 40.0;
    }
    publish(media, FPS, FRAMES, again);
    let fresh = pose(&comp);
    assert_ne!(fresh, plain, "the second solve is a different answer");
    let resolved = pose(&nudged);
    assert!((resolved.position.0 - (fresh.position.0 + 50.0)).abs() < 1e-9);
    assert!((resolved.rotation_deg.1 - (fresh.rotation_deg.1 + 3.0)).abs() < 1e-9);
    clear();
}

#[test]
fn cancelling_leaves_no_cache_entry_and_a_clean_rerun() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let key = AnalysisKey::new(
        &fingerprint("cancel"),
        AnalysisSettings::default(),
        &MaskTrack::default(),
    );

    let cancel = AtomicBool::new(false);
    let mut first = job(media, "cancel", MaskTrack::default());
    first.key = Some(key);
    let log = Mutex::new(Vec::new());
    let out = analyse(first, &cancel, &|step| {
        if let Progress::Tracking { done, .. } = step {
            if done >= 5 {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        if let Ok(mut held) = log.lock() {
            held.push(step);
        }
    });
    assert_eq!(out, Err(AnalysisError::Cancelled));
    let steps = log.into_inner().unwrap();
    assert!(
        !steps.contains(&Progress::Solving),
        "a cancelled run got as far as solving"
    );

    assert!(read_sidecar(dir.path(), key).is_none());
    assert!(
        solved(media, 0).is_none(),
        "a cancelled run published a solve"
    );

    let clean = AtomicBool::new(false);
    let mut again = job(media, "cancel", MaskTrack::default());
    again.key = Some(key);
    let (out, _) = run_here(again, &clean);
    assert!(out.is_ok(), "the rerun after a cancel found nothing broken");
    clear();
}

#[test]
fn a_cache_hit_and_a_rebuild_are_the_same_bytes() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let key = AnalysisKey::new(
        &fingerprint("cache"),
        AnalysisSettings::default(),
        &MaskTrack::default(),
    );
    let cancel = AtomicBool::new(false);

    let mut first = job(media, "cache", MaskTrack::default());
    first.key = Some(key);
    let (fps, clip_frames, solve) = run_here(first, &cancel).0.unwrap();
    write_sidecar(dir.path(), key, fps, clip_frames, &filed(&solve));
    let written = std::fs::read(dir.path().join(key.file_name())).unwrap();

    let (read_fps, read_clip, read_solve) =
        read_sidecar(dir.path(), key).expect("the sidecar is there");
    assert_eq!(read_fps, fps);
    assert_eq!(
        read_clip, clip_frames,
        "the clip's own length did not survive the round trip, so a cached              partial solve would read back as a whole one"
    );
    assert_eq!(
        read_solve,
        filed(&solve),
        "the round trip changed the solve"
    );
    assert_eq!(
        encode(key, read_fps, read_clip, &read_solve).unwrap(),
        written,
        "re-encoding what was read gives different bytes"
    );

    let mut again = job(media, "cache", MaskTrack::default());
    again.key = Some(key);
    let (fps_again, clip_again, solve_again) = run_here(again, &cancel).0.unwrap();
    assert_eq!(fps_again, fps);
    assert_eq!(
        encode(key, fps_again, clip_again, &filed(&solve_again)).unwrap(),
        written,
        "a rebuild and a cache hit are not the same bits"
    );

    let other = AnalysisKey::new(
        &fingerprint("cache"),
        AnalysisSettings {
            density: 0,
            ..AnalysisSettings::default()
        },
        &MaskTrack::default(),
    );
    assert!(read_sidecar(dir.path(), other).is_none());
    let mut future = written.clone();
    future[7] = 0xff;
    future[8] = 0xff;
    assert!(decode(&future, key).is_none(), "a newer file was believed");
    assert!(decode(b"not ours at all", key).is_none());

    std::fs::remove_file(dir.path().join(key.file_name())).unwrap();
    assert!(read_sidecar(dir.path(), key).is_none());
    let mut rebuilt = job(media, "cache", MaskTrack::default());
    rebuilt.key = Some(key);
    let (fps_rebuilt, clip_rebuilt, solve_rebuilt) = run_here(rebuilt, &cancel).0.unwrap();
    assert_eq!(
        encode(key, fps_rebuilt, clip_rebuilt, &filed(&solve_rebuilt)).unwrap(),
        written,
        "a rebuild after a delete is not what was deleted"
    );
    clear();
}

#[test]
fn a_masked_region_births_no_tracks() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let cancel = AtomicBool::new(false);

    let mut tracked = layer(
        "shot",
        LayerKind::Footage {
            item: Uuid::now_v7(),
        },
        secs(1, 1),
    );
    tracked.masks.push(lumit_core::mask::Mask::rectangle(
        20.0,
        20.0,
        (W / 2) as f64 - 40.0,
        (H / 2) as f64 - 40.0,
    ));
    let track = MaskTrack::of(&tracked, AnalysisSettings::default(), 1.0);
    let masks = track.at(0.0);
    assert_eq!(masks.len(), 1);
    assert!(
        !track.animated(),
        "a drawn rectangle does not move on its own"
    );

    let inside = |set: &lumit_track::TrackSet, mask: &ExclusionMask| -> usize {
        set.tracks()
            .iter()
            .flat_map(|t| t.points.iter())
            .filter(|p| mask.excludes(p.x, p.y))
            .count()
    };

    let media = Uuid::now_v7();
    let unmasked = track_frames(
        job(media, "unmasked", MaskTrack::default()),
        &cancel,
        &|_| {},
    )
    .unwrap()
    .2;
    let masked = track_frames(job(media, "masked", track.clone()), &cancel, &|_| {})
        .unwrap()
        .2;

    assert!(
        inside(&unmasked, &masks[0]) > 0,
        "the region is empty even unmasked, so masking it proves nothing"
    );
    assert_eq!(
        inside(&masked, &masks[0]),
        0,
        "a track lived inside a masked region"
    );
    assert!(
        masked.tracks().len() > unmasked.tracks().len() / 2,
        "masking a quarter of the frame cost most of the tracks"
    );
    clear();
}

#[test]
fn opening_a_project_reads_its_cached_solves_back() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let (mut doc, comp) = linked_document(media);
    online(&mut doc, media, "warm-open");

    let key = AnalysisKey::new(
        &fingerprint("warm-open"),
        AnalysisSettings::default(),
        &MaskTrack::default(),
    );
    let solve = written_solve();
    write_sidecar(dir.path(), key, FPS, FRAMES, &filed(&solve));
    assert_eq!(
        linked_pose(&Arc::new(doc.clone()), &comp, 0.0).map(|l| l.state),
        Some(lumit_core::track::LinkState::Unresolved),
        "the store starts empty, so the link starts unresolved"
    );

    let jobs = warm_jobs(&doc);
    assert_eq!(jobs.len(), 1, "one tracked clip, one warm job");
    assert_eq!(
        jobs[0].key,
        Some(key),
        "the warm pass asked for a different analysis from the one on disk"
    );
    assert!(!jobs[0].analyse, "a warm job may never start tracking");
    warm(jobs);

    let mut waited = 0;
    while !matches!(progress(media), Some(Progress::Done)) {
        assert!(waited < 500, "the warm pass never finished");
        std::thread::sleep(std::time::Duration::from_millis(10));
        waited += 1;
    }

    for n in [0i64, 5, FRAMES as i64 - 1] {
        let got = linked_pose(&Arc::new(doc.clone()), &comp, n as f64 / FPS)
            .expect("the comp has a camera");
        assert_eq!(
            got.state,
            lumit_core::track::LinkState::Derived,
            "frame {n} did not resolve without Analyse being pressed"
        );
        assert_eq!(Some(got.pose), solved(media, n).and_then(|s| s.pose(n)));
    }

    clear();
    assert!(
        solved(media, 0).is_none(),
        "closing kept the solve in the store"
    );
    assert!(
        read_sidecar(dir.path(), key).is_some(),
        "closing deleted the sidecar it must never touch"
    );
}

fn nested_pan(frames: usize) -> (Arc<Document>, Uuid, Layer) {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::model::SolidDef;

    let mut doc = Document::new();
    let nested_id = Uuid::now_v7();
    let (cw, ch) = (1280u32, 720u32);

    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Field".into(),
        colour: LinearColour([0.5, 0.5, 0.5, 1.0]),
        width: cw + 400,
        height: ch + 400,
        extra: serde_json::Map::new(),
    }));
    let mut field = layer(
        "field",
        LayerKind::Solid { def },
        secs(frames as i64, FPS as i64),
    );
    field.transform.anchor_x = Property::fixed(f64::from(cw + 400) / 2.0);
    field.transform.anchor_y = Property::fixed(f64::from(ch + 400) / 2.0);
    field.transform.position_y = Property::fixed(f64::from(ch) / 2.0);
    field.transform.position_x = Property {
        animation: Animation::Keyframed(vec![
            Keyframe {
                time: Rational::new(0, 1).unwrap(),
                value: f64::from(cw) / 2.0,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
            Keyframe {
                time: Rational::new(frames as i64, FPS as i64).unwrap(),
                value: f64::from(cw) / 2.0 + 60.0,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
        ]),
        extra: serde_json::Map::new(),
    };
    field.effects.push(
        lumit_core::fx::builtins::instantiate("fractal_noise").expect("the effect is registered"),
    );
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
        id: nested_id,
        name: "nested".into(),
        width: cw,
        height: ch,
        frame_rate: FrameRate::new(FPS as u32, 1).unwrap(),
        duration: Duration(Rational::new(frames as i64, FPS as i64).unwrap()),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers: vec![field],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    let mut precomp = layer(
        "nested",
        LayerKind::Precomp { comp: nested_id },
        secs(frames as i64, FPS as i64),
    );
    precomp.effects.push(
        lumit_core::fx::builtins::instantiate(CAMERA_TRACK).expect("the effect is registered"),
    );
    (Arc::new(doc), nested_id, precomp)
}

#[test]
fn a_precomp_analysis_follows_rendered_frames_at_the_analysis_raster() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    const N: usize = 10;
    let (doc, nested_id, precomp) = nested_pan(N);

    let mut source = match CompLuma::open(Arc::clone(&doc), nested_id) {
        Some(s) => s,
        None => {
            eprintln!("skipping: no GPU adapter");
            return;
        }
    };
    assert_eq!(source.info(), (N, 960, 540, FPS));
    assert!((source.analysis_scale() - 0.75).abs() < 1e-6);
    let first = source.luma(0).expect("the compositor rendered a frame");
    assert_eq!(first.len(), 960 * 540);
    let later = source.luma(N - 1).expect("and the last one");
    assert_ne!(
        first, later,
        "the source handed back the same picture twice"
    );
    drop(source);

    let cancel = AtomicBool::new(false);
    let (fps, total, set, scale) = track_frames(
        job_for_precomp(&doc, &precomp, true).unwrap(),
        &cancel,
        &|_| {},
    )
    .expect("the rendered frames were tracked");
    assert_eq!((fps, total), (FPS, N));
    assert!((scale - 0.75).abs() < 1e-6);
    let carried = set
        .tracks()
        .iter()
        .filter(|t| t.points.len() > N / 2)
        .count();
    assert!(
        carried >= MIN_CARRIED,
        "only {carried} of {} features survived the rendered comp",
        set.tracks().len()
    );

    let stopped = AtomicBool::new(true);
    assert_eq!(
        track_frames(
            job_for_precomp(&doc, &precomp, true).unwrap(),
            &stopped,
            &|_| {}
        )
        .err(),
        Some(AnalysisError::Cancelled)
    );
    clear();
}

struct PlaneShot;

impl PlaneShot {
    const FRAMES: usize = 14;

    fn warp(n: usize) -> Mat3 {
        let d = n as f64;
        let (cx, cy) = (W as f64 / 2.0, H as f64 / 2.0);
        let to = [[1.0, 0.0, -cx], [0.0, 1.0, -cy], [0.0, 0.0, 1.0]];
        let fro = [[1.0, 0.0, cx], [0.0, 1.0, cy], [0.0, 0.0, 1.0]];
        let m = [
            [1.0, 0.0, 2.1 * d],
            [0.0, 1.0, -1.3 * d],
            [0.00012 * d, 0.00006 * d, 1.0],
        ];
        mul3(fro, mul3(m, to))
    }

    fn corner_at(n: usize, p: [f64; 2]) -> [f64; 2] {
        lumit_track::geom::project(&Self::warp(n), p).expect("the fixture's warps stay finite")
    }
}

impl LumaFrames for PlaneShot {
    fn info(&self) -> (usize, u32, u32, f64) {
        (Self::FRAMES, W as u32, H as u32, FPS)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        if n >= Self::FRAMES {
            return None;
        }
        let back = invert(Self::warp(n))?;
        let mut out = vec![0.35f32; W * H];
        for y in 0..H {
            for x in 0..W {
                let p = lumit_track::geom::project(&back, [x as f64, y as f64])?;
                if (30.0..370.0).contains(&p[0]) && (20.0..280.0).contains(&p[1]) {
                    out[y * W + x] = texture(p[0], p[1]);
                }
            }
        }
        Some(out)
    }
}

fn invert(m: Mat3) -> Option<Mat3> {
    let adj = [
        [
            m[1][1] * m[2][2] - m[1][2] * m[2][1],
            m[0][2] * m[2][1] - m[0][1] * m[2][2],
            m[0][1] * m[1][2] - m[0][2] * m[1][1],
        ],
        [
            m[1][2] * m[2][0] - m[1][0] * m[2][2],
            m[0][0] * m[2][2] - m[0][2] * m[2][0],
            m[0][2] * m[1][0] - m[0][0] * m[1][2],
        ],
        [
            m[1][0] * m[2][1] - m[1][1] * m[2][0],
            m[0][1] * m[2][0] - m[0][0] * m[2][1],
            m[0][0] * m[1][1] - m[0][1] * m[1][0],
        ],
    ];
    let det = m[0][0] * adj[0][0] + m[0][1] * adj[1][0] + m[0][2] * adj[2][0];
    (det.abs() > 1e-12).then(|| adj.map(|row| row.map(|v| v / det)))
}

const PIN_QUAD: Quad = [[90.0, 60.0], [300.0, 60.0], [90.0, 230.0], [300.0, 230.0]];

fn planar_job(track: Uuid, tag: &str) -> Job {
    let settings = AnalysisSettings::default();
    let masks = MaskTrack::default().within(quad_outline(PIN_QUAD));
    Job {
        media: track,
        key: Some(AnalysisKey::new(&fingerprint(tag), settings, &masks)),
        settings,
        kind: JobKind::Planar { quad: PIN_QUAD },
        masks,
        open: Box::new(|| Some(Box::new(PlaneShot) as Box<dyn LumaFrames>)),
        analyse: true,
        range: None,
    }
}

#[test]
fn a_planar_analysis_follows_a_surface_and_writes_a_corner_pin() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());

    let effect = Uuid::now_v7();
    let cancel = AtomicBool::new(false);
    let (out, log) = run_here_answer(planar_job(effect, "planar"), &cancel);
    let (fps, clip_frames, answer) = out.expect("a textured plane is followable");
    assert_eq!(fps, FPS);
    assert_eq!(clip_frames, PlaneShot::FRAMES);
    assert!(
        log.contains(&Progress::Solving),
        "the planar half publishes the same readings the camera half does"
    );
    let Answer::Planar(track) = answer else {
        panic!("a planar job answered with a camera solve");
    };
    assert_eq!(
        track.frames.len(),
        PlaneShot::FRAMES,
        "every frame of a clean slide should be followed"
    );

    let mut worst = 0.0f64;
    for f in &track.frames {
        let n = usize::try_from(f.frame).unwrap();
        for (got, corner) in f.corners.iter().zip(PIN_QUAD) {
            let want = PlaneShot::corner_at(n, corner);
            worst = worst.max((got[0] - want[0]).hypot(got[1] - want[1]));
        }
    }
    assert!(worst < 1.5, "worst corner error {worst} px");
    assert_eq!(track.reanchors, 0);
    assert!(
        track.frames.iter().skip(1).all(|f| f.inliers > 100),
        "the surface should carry a crowd of correspondences, not a handful"
    );

    publish_planar(effect, fps, clip_frames, *track);
    let store = Store;
    let range = store
        .planar_range(effect)
        .expect("the track is in the store");
    assert_eq!(range.fps, FPS);
    assert_eq!(
        (range.first_frame, range.last_frame),
        (0, PlaneShot::FRAMES as i64 - 1)
    );
    assert!(store.planar_corners(effect, 5).is_some());
    assert!(
        store.planar_corners(Uuid::now_v7(), 5).is_none(),
        "a different instance is a different answer, not this one"
    );

    let media = Uuid::now_v7();
    let span = secs(PlaneShot::FRAMES as i64, FPS as i64);
    let mut shot = layer("shot", LayerKind::Footage { item: media }, span);
    let mut fx = lumit_core::fx::builtins::instantiate(PLANAR_TRACK).unwrap();
    fx.id = effect;
    shot.effects.push(fx);
    let target = layer("screen", LayerKind::Null, span);
    let (tracked_id, target_id) = (shot.id, target.id);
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
        duration: Duration(Rational::new(PlaneShot::FRAMES as i64, FPS as i64).unwrap()),
        background: LinearColour([0.0, 0.0, 0.0, 1.0]),
        work_area: None,
        layers: vec![target, shot],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    let comp_id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));

    let op = lumit_core::track::corner_pin_from_track(
        &doc, comp_id, tracked_id, effect, target_id, &store,
    )
    .expect("a track in the store writes a pin");
    lumit_core::ops::apply(&mut doc, &op).unwrap();
    let pinned = doc
        .comp(comp_id)
        .unwrap()
        .layers
        .iter()
        .find(|l| l.id == target_id)
        .unwrap()
        .effects
        .last()
        .expect("the pin was appended");
    assert_eq!(pinned.effect.match_name, "corner_pin");
    let read = |id: &str, t: f64| match pinned.param(id) {
        Some(EffectValue::Float(p)) => p.value_at(t),
        _ => panic!("the pin has no {id}"),
    };
    for n in [0usize, 6, 13] {
        let t = n as f64 / FPS;
        let want = PlaneShot::corner_at(n, PIN_QUAD[0]);
        let got = (read("upper_left_x", t), read("upper_left_y", t));
        assert!(
            (got.0 - want[0]).hypot(got.1 - want[1]) < 1.5,
            "the pin's upper left is {got:?} at frame {n}, wanted {want:?}"
        );
    }
    clear();
}
