use super::*;

fn shot(from: i64) -> CameraSolve {
    let mut solve = written_solve();
    for pose in &mut solve.poses {
        pose.frame += from;
        pose.position[1] = from as f64;
    }
    solve
}

fn cut_up(media: Uuid) -> Document {
    let (mut doc, mut comp) = linked_document(media);
    let shot = comp.layers.pop().expect("the shot");
    let placed = |from: i64, frames: u32, name: &str| {
        let mut layer = shot.clone();
        layer.id = Uuid::now_v7();
        layer.start_offset = secs(-from, FPS as i64);
        layer.effects = vec![lumit_core::fx::builtins::instantiate(name).expect("built in")];
        let rows = layer.effects.iter_mut().flat_map(|e| &mut e.params);
        for p in rows.filter(|p| p.id == "frames") {
            p.value = EffectValue::Choice(frames);
        }
        layer
    };
    comp.layers = vec![
        placed(0, 0, PLANAR_TRACK),
        placed(0, 1, CAMERA_TRACK),
        placed(240, 1, CAMERA_TRACK),
        placed(5, 1, CAMERA_TRACK),
    ];
    doc.items
        .retain(|i| !matches!(i, ProjectItem::Composition(_)));
    doc.items.push(ProjectItem::Composition(comp.into()));
    online(&mut doc, media, "cut-up");
    doc
}

#[test]
fn two_shots_of_one_file_each_keep_their_own_solve() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let (doc, comp) = linked_document(media);

    let started = |from: i64| {
        let mut comp = comp.clone();
        for layer in &mut comp.layers {
            if matches!(layer.kind, LayerKind::Footage { .. }) {
                layer.start_offset = secs(-from, FPS as i64);
            }
        }
        comp
    };
    publish(media, FPS, 500, shot(0));
    publish(media, FPS, 500, shot(240));

    let doc = Arc::new(doc);
    for from in [0, 240] {
        let got = linked_pose(&doc, &started(from), 0.5).expect("a camera");
        assert_eq!(got.state, lumit_core::track::LinkState::Derived);
        assert_eq!(got.pose.position.1, from as f64, "the shot at {from}");
    }

    publish(media, FPS, 500, shot(10));
    assert_eq!(solved(media, 0).map(|s| s.first_frame), Some(10));
    assert_eq!(solved(media, 250).map(|s| s.first_frame), Some(240));
    clear();
}

#[test]
fn a_project_opened_again_asks_for_every_shot() {
    let jobs = warm_jobs(&cut_up(Uuid::now_v7()));
    let cameras: Vec<_> = jobs
        .iter()
        .filter(|job| job.kind == JobKind::Camera)
        .filter_map(|job| job.range.map(|(a, _)| (a * FPS).round()))
        .collect();
    assert_eq!(cameras, [0.0, 240.0]);
}

#[test]
fn every_shot_of_a_file_reaches_another_machine() {
    let _serial = serially();
    let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let media = Uuid::now_v7();
    let doc = cut_up(media);

    with_cache(here.path());
    let cameras = warm_jobs(&doc).into_iter();
    for (job, from) in cameras
        .filter(|job| job.kind == JobKind::Camera)
        .zip([0, 240])
    {
        let answer = Answer::Camera(Box::new(shot(from)));
        write_sidecar(here.path(), job.key.expect("a key"), FPS, 500, &answer);
    }
    let sent: Vec<_> = crate::sent::files(&doc)
        .into_iter()
        .filter_map(|(id, path)| Some((id, std::fs::read(path).ok()?)))
        .collect();
    assert_eq!(sent.len(), 2);

    with_cache(there.path());
    let mut turned = doc.clone();
    for item in &mut turned.items {
        if let ProjectItem::Composition(comp) = item {
            Arc::make_mut(comp).layers.swap(1, 2);
        }
    }
    for (id, bytes) in &sent {
        assert!(crate::sent::adopt(&turned, *id, bytes));
    }
    assert_eq!(solved(media, 0).map(|s| s.first_frame), Some(0));
    assert_eq!(solved(media, 250).map(|s| s.first_frame), Some(240));

    let last = &warm_jobs(&doc)[2];
    std::fs::remove_file(there.path().join(last.key.expect("a key").file_name())).unwrap();
    clear();
    for open in [(|_| true) as fn(Uuid) -> bool, |_| false] {
        let again = crate::retained::ExportAnalyses::on_disk(open).read_back(&doc);
        assert_eq!(progress(media), open(doc.id).then_some(Progress::Done));
        clear();
        again.with(|| assert_eq!(solved(media, 0).map(|s| s.first_frame), Some(0)));
    }
    crate::sent::warm(&doc);
    publish(media, FPS, 500, shot(10));
    let closed = crate::retained::ExportAnalyses::on_disk(|_| false).read_back(&doc);
    assert_eq!(progress(media), Some(Progress::Done), "another project's");
    assert_eq!(solved(media, 0).map(|s| s.first_frame), Some(10));
    closed.with(|| assert_eq!(solved(media, 0).map(|s| s.first_frame), Some(0)));
    clear();
}

#[test]
fn closing_a_project_lets_go_of_what_its_clips_were_tracked_for() {
    let media = Uuid::now_v7();
    let (mut doc, mut comp) = linked_document(media);
    let shot = comp.layers.last_mut().expect("the shot");
    let (from, to) = (Rational::ZERO, Rational::new(1, 1).expect("a duration"));
    let plays = lumit_core::sequence::ClipSource::Comp(Uuid::now_v7());
    let mut clip = lumit_core::sequence::Clip::new(plays, from, to, from, to);
    let tracked = [
        PLANAR_TRACK,
        track_points::MATCH_NAME,
        bake_points::MATCH_NAME,
    ];
    clip.effects = tracked
        .map(|name| lumit_core::fx::builtins::instantiate(name).expect("built in"))
        .into();
    let worn: Vec<Uuid> = clip.effects.iter().map(|e| e.id).collect();
    shot.kind = LayerKind::Sequence {
        clips: vec![clip].into(),
    };
    doc.items.pop();
    doc.items.push(ProjectItem::Composition(comp.into()));

    let owned = owned_ids(&doc);
    assert!(worn.iter().all(|id| owned.contains(id)));
}

#[test]
fn an_export_keeps_the_solve_until_its_last_frame() {
    let _serial = serially();
    let media = Uuid::now_v7();
    let doc = cut_up(media);
    publish(media, FPS, 500, shot(0));
    let export = crate::retained::ExportAnalyses::new(&doc);
    forget(&owned_ids(&doc));
    assert!(solved(media, 0).is_none());
    let older = crate::retained::ExportAnalyses::new(&doc);
    publish(media, FPS, 500, shot(240));
    export.with(|| assert_eq!(solved(media, 0).unwrap().first_frame, 0));
    older.with(|| assert!(solved(media, 0).is_none()));
    drop(export);
    assert_eq!(solved(media, 0).unwrap().first_frame, 240);
    clear();
}

#[test]
fn closing_during_analysis_stops_the_job_and_discards_its_answer() {
    let _serial = serially();
    let media = Uuid::now_v7();
    let flag = Arc::new(AtomicBool::new(false));
    jobs().lock().unwrap().running = Some((media, flag.clone()));
    report(media, Progress::Solving);
    forget(&[media]);
    assert!(flag.load(Ordering::Relaxed));
    solve::file(
        media,
        JobKind::Camera,
        FPS,
        500,
        Answer::Camera(Box::new(shot(0))),
        &flag,
    );
    report(media, Progress::Solving);
    finish(media, Some(Progress::Done));
    assert!(solved(media, 0).is_none());
    assert!(progress(media).is_none());
    assert!(jobs().lock().unwrap().running.is_none());
}
