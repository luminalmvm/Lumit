use super::*;
use lumit_core::model::{Composition, LinearColour, ProjectItem};
use lumit_core::time::{Duration, FrameRate, Rational};

fn run_with(queue: Vec<Item>) -> Run {
    Run {
        state: super::super::State::Idle,
        handle: None,
        child: None,
        next_id: queue.len() as u32 + 1,
        queue,
        groups: Vec::new(),
        running: false,
        current: None,
        direct_unread: false,
        awake: None,
        landed_jobs: Vec::new(),
    }
}

fn item(id: u32, doc: &Arc<Document>, comp: Uuid, state: ItemState) -> Item {
    Item {
        id,
        relinks: Vec::new(),
        kept: None,
        comp_name: format!("comp {id}"),
        source: Source::Document(doc.clone()),
        comp,
        spec: BridgeExportSpec::default(),
        out_path: format!("out_{id}.mp4"),
        state,
        paused: false,
        armed: false,
        started: None,
        version: Vec::new(),
        group: None,
        facts: Default::default(),
        left: None,
        tries: Default::default(),
        fault: None,
    }
}

fn project() -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let id = Uuid::now_v7();
    let comp = Composition {
        id,
        name: "Scene".into(),
        width: 32,
        height: 16,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(1, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        groups: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        beat_grid: None,
        extra: Default::default(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id)
}

fn store(dir: &Path) -> Store {
    Store {
        dir: dir.to_owned(),
        ..Store::default()
    }
}

fn names(run: &Run) -> Vec<&str> {
    run.queue.iter().map(|i| i.comp_name.as_str()).collect()
}

fn snapshots(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|f| {
            let name = f.as_ref().unwrap().file_name();
            name.to_string_lossy().ends_with(SNAPSHOT)
        })
        .count()
}

#[test]
fn a_saved_queue_comes_back_without_its_broken_items() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, comp) = project();
    let (other, elsewhere) = project();
    let done = ItemState::Done {
        seconds: 1,
        bytes: 1,
    };
    let mut run = run_with(vec![
        item(1, &doc, comp, ItemState::Waiting),
        item(2, &doc, comp, ItemState::Running),
        item(3, &other, elsewhere, done),
        item(4, &doc, comp, ItemState::Failed("no room".into())),
        item(5, &doc, comp, ItemState::Waiting),
        item(6, &doc, comp, ItemState::Waiting),
    ]);
    run.queue[1].tries.folders = vec!["there/.lumit-export-1".into()];
    let (clip, stills) = (vec!["out_4.mov".to_owned()], vec!["out_4.png".to_owned()]);
    (run.queue[3].facts.finished, run.queue[3].facts.failed) = (clip.clone(), stills.clone());
    let mut first = store(dir.path());
    first.save(Queue::capture(&run)).unwrap();
    first.save(Queue::capture(&run)).unwrap();
    assert_eq!(snapshots(dir.path()), 1);

    let file = dir.path().join(QUEUE);
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let jobs = saved["jobs"].as_array_mut().unwrap();
    assert_eq!(jobs.len(), 6);
    assert_eq!(jobs[2]["document"], "");
    jobs[0]["spec"].as_object_mut().unwrap().remove("metadata");
    jobs[0].as_object_mut().unwrap().remove("facts");
    jobs[4]["comp"] = Value::String(elsewhere.to_string());
    jobs[5]["path"] = Value::Null;
    std::fs::write(&file, saved.to_string()).unwrap();

    let mut back = run_with(Vec::new());
    let (before, stopped) = store(dir.path()).load().unwrap().install(&mut back);
    assert_eq!(names(&back), ["comp 1", "comp 2", "comp 3", "comp 4"]);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].tries.folders, back.queue[1].tries.folders);
    assert!(stopped.contains(Path::new("there")));
    assert!(!back.queue[0].paused);
    assert!(back.queue[1].paused && matches!(back.queue[1].state, ItemState::Waiting));
    let finished = &back.queue[2];
    assert!(matches!(finished.source, Source::Finished) && finished.facts.earlier);
    let frames = if cfg!(feature = "media") { 30 } else { 0 };
    assert_eq!((finished.facts.height, finished.facts.frames), (16, frames));
    let partly = &back.queue[3];
    assert!(matches!(partly.state, ItemState::Failed(_)));
    let part = partly.facts.partly(&partly.state).unwrap();
    assert_eq!((part.finished, part.failed), (clip, stills));
    assert_eq!(partly.facts.partly(&ItemState::Waiting), None);
}

#[test]
fn only_the_newest_finished_exports_are_kept() {
    let (doc, comp) = project();
    let done = ItemState::Done {
        seconds: 1,
        bytes: 1,
    };
    let mut queue: Vec<_> = (0..=FINISHED as u32)
        .map(|id| item(id, &doc, comp, done.clone()))
        .collect();
    queue.insert(0, item(99, &doc, comp, ItemState::Waiting));
    let kept = Queue::capture(&run_with(queue));
    let names: Vec<_> = kept
        .jobs
        .iter()
        .map(|(_, j)| j.comp_name.as_str())
        .collect();
    assert_eq!(names.len(), FINISHED + 1);
    assert_eq!(names[..2], ["comp 99", "comp 1"]);
}

#[test]
fn a_damaged_queue_is_kept_with_its_snapshots_and_the_next_one_saved() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(QUEUE);
    let (doc, comp) = project();
    let run = run_with(vec![item(1, &doc, comp, ItemState::Waiting)]);
    let mut first = store(dir.path());
    first.save(Queue::capture(&run)).unwrap();
    let mut torn = std::fs::read(&file).unwrap();
    torn.pop();
    std::fs::write(&file, &torn).unwrap();

    let mut second = store(dir.path());
    assert!(second.load().unwrap().jobs.is_empty() && second.damaged);
    assert_eq!(std::fs::read(dir.path().join(UNREADABLE)).unwrap(), torn);
    second.save(Queue::capture(&run)).unwrap();
    assert_eq!(snapshots(dir.path()), 2);

    let mut third = store(dir.path());
    assert!(third.load().unwrap().jobs.len() == 1 && !third.damaged);
    let backup = dir.path().join("edit.queued.lum.backup");
    std::fs::write(&backup, b"mine").unwrap();
    third.save(Queue::default()).unwrap();
    let kept = dir.path().join(&first.held[0].1);
    assert_eq!(snapshots(dir.path()), 1);
    assert!(lumit_project::open(&kept).is_ok());
    assert_eq!(std::fs::read(backup).unwrap(), b"mine");
}

#[test]
fn a_queue_that_cannot_be_read_for_now_stays_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(QUEUE);
    std::fs::create_dir(&file).unwrap();
    let mut store = store(dir.path());
    assert!(store.load().is_err() && !store.damaged);
    assert!(file.exists() && !dir.path().join(UNREADABLE).exists());
}

#[test]
fn carrying_on_leaves_a_file_that_came_since_alone() {
    use super::super::carry::aim;
    let dir = tempfile::tempdir().unwrap();
    let (doc, comp) = project();
    let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let row = |id, name| Item {
        out_path: at(name),
        ..item(id, &doc, comp, ItemState::Waiting)
    };
    let mut run = run_with(vec![row(1, "shot.mp4"), row(2, "shot_2.mp4")]);
    let mut name = |start: bool, carrying| {
        if start {
            run.queue[0].out_path = at("shot.mp4");
        }
        aim(&mut run, 0, carrying);
        run.queue[0].out_path.clone()
    };
    assert_eq!(name(true, false), at("shot.mp4"));
    std::fs::write(at("shot.mp4"), b"finished").unwrap();
    assert_eq!(name(false, true), at("shot_3.mp4"));
    assert_eq!(name(true, false), at("shot.mp4"));
    assert_eq!(name(false, true), at("shot.mp4"));
}

#[test]
fn an_export_that_landed_as_the_app_ended_comes_back_done() {
    let dir = tempfile::tempdir().unwrap();
    let (doc, comp) = project();
    let shot = dir.path().join("shot.mp4");
    let folder = dir.path().join(".lumit-export-1");
    let landed = |interrupted, over, began| {
        let mut row = item(1, &doc, comp, ItemState::Waiting);
        if interrupted {
            row.state = ItemState::Running;
        }
        row.out_path = shot.to_string_lossy().into_owned();
        row.tries.folders = vec![folder.clone()];
        (row.tries.over, row.tries.began) = (over, began);
        let queue = Queue::capture(&run_with(vec![row]));
        let (before, _) = queue.install(&mut run_with(Vec::new()));
        before[0].landed(30).map(|(state, _)| state)
    };
    let now = super::super::facts::now();
    assert!(landed(true, false, now).is_none(), "nothing was written");

    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("shot.mp4"), b"finished").unwrap();
    let done = landed(true, false, now);
    assert!(matches!(done, Some(ItemState::Done { bytes: 8, .. })));
    assert!(!folder.exists() && std::fs::read(&shot).unwrap() == b"finished");

    assert!(matches!(
        landed(true, true, now),
        Some(ItemState::Done { .. })
    ));
    assert!(landed(false, true, now).is_none(), "stopped by hand");
    assert!(landed(true, true, now + 60).is_none(), "an earlier export");
}

#[test]
fn a_drive_that_is_still_out_is_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("drive").join(".lumit-export-1");
    let here = dir.path().join(".lumit-export-2");
    std::fs::create_dir(&here).unwrap();
    std::fs::write(here.join(".frames"), b"not frames").unwrap();
    let (doc, comp) = project();
    let failed = ItemState::Failed("Input/output error".into());
    let mut row = item(9_003, &doc, comp, failed);
    row.tries.folders = vec![out.clone(), here];
    super::super::slot().lock().unwrap().queue.push(row);
    super::super::carry::look_again();
    let folders = {
        let run = super::super::slot().lock().unwrap();
        let item = run.queue.iter().find(|item| item.id == 9_003).unwrap();
        item.tries.folders.clone()
    };
    super::super::queue_remove(9_003);
    assert_eq!(folders, [out]);
}

#[cfg(feature = "media")]
#[test]
fn an_export_is_looked_for_again_once_its_drive_is_back() {
    let dir = tempfile::tempdir().unwrap();
    let away = dir.path().join("away");
    std::fs::create_dir_all(away.join(".lumit-export-1")).unwrap();
    std::fs::write(away.join(".lumit-export-1/shot.mp4"), b"finished").unwrap();
    let drive = dir.path().join("drive");
    let folder = drive.join(".lumit-export-1");
    let shot = drive.join("shot.mp4");
    let (doc, comp) = project();
    let failed = ItemState::Failed("Input/output error".into());
    let mut row = item(9_002, &doc, comp, failed);
    row.out_path = shot.to_string_lossy().into_owned();
    row.tries.folders = vec![folder.clone()];
    row.tries.keep_out_of_reach();
    super::super::slot().lock().unwrap().queue.push(row);
    let look = || {
        super::super::carry::look_again();
        let run = super::super::slot().lock().unwrap();
        let item = run.queue.iter().find(|item| item.id == 9_002).unwrap();
        (item.tries.folders.len(), item.state.clone())
    };
    assert!(matches!(look(), (1, ItemState::Failed(_))));
    std::fs::rename(&away, &drive).unwrap();
    let mut back = look();
    for _ in 0..500 {
        if back.0 == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        back = look();
    }
    super::super::queue_remove(9_002);
    assert!(matches!(back, (0, ItemState::Done { bytes: 8, .. })));

    let mut gone = super::super::carry::Tries {
        folders: vec![folder.clone()],
        ..Default::default()
    };
    gone.keep_out_of_reach();
    assert!(gone.folders.is_empty() && !folder.exists());
}

#[test]
fn a_kept_export_outlives_an_update_that_changes_nothing() {
    let (doc, comp) = project();
    let mut row = item(9_001, &doc, comp, ItemState::Waiting);
    row.facts.missing = true;
    super::super::slot().lock().unwrap().queue.push(row);
    let row = || {
        let run = super::super::slot().lock().unwrap();
        let item = run.queue.iter().find(|item| item.id == 9_001).unwrap();
        (item.facts.missing, item.out_path.clone())
    };
    let same = BridgeExportSpec::default();
    super::super::queue_update(9_001, &same, "out_9001.mp4").unwrap();
    assert!(row().0, "nothing was read again");
    super::super::queue_update(9_001, &same, "other.mp4").unwrap();
    assert_eq!(row(), (false, "other.mp4".into()));
    super::super::queue_remove(9_001);
}
