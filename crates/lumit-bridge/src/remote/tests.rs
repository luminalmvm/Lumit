use super::*;
use lumit_media::encode::{ColourTags, Encoder, Metadata, VideoCodec, VideoSettings};

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(90), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A clip of `frames` frames of noise, which no encoder makes small.
fn clip(path: &Path, frames: u32, seed: u32) {
    let (width, height) = (320, 240);
    let settings = VideoSettings {
        codec: VideoCodec::H264,
        width,
        height,
        fps_num: 30,
        fps_den: 1,
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::default(),
        depth: lumit_media::encode::BitDepth::Eight,
    };
    let mut encoder = Encoder::open(path, Some(&settings), None, &Metadata::new()).unwrap();
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    for _ in 0..frames {
        let frame: Vec<u8> = (0..width * height * 4)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            })
            .collect();
        encoder.write_rgba(&frame).unwrap();
    }
    encoder.finish().unwrap();
}

type Slot = Arc<Mutex<Option<Arc<Remote>>>>;

type Heard = Arc<Mutex<Vec<BridgeRemoteSay>>>;

struct Rig {
    dir: tempfile::TempDir,
    sender: Slot,
    worker: Slot,
    said_by_worker: Heard,
    project: crate::api::project::ProjectReference,
    comp: CompositionReference,
    second: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        for slot in [&self.sender, &self.worker] {
            if let Some(remote) = slot.lock().unwrap().take() {
                remote.shut();
            }
        }
        let _ = self.project.close();
        crate::footage::LIMITS.set(0, 0);
    }
}

impl Rig {
    fn sender(&self) -> Arc<Remote> {
        self.sender.lock().unwrap().clone().unwrap()
    }

    fn worker(&self) -> Arc<Remote> {
        self.worker.lock().unwrap().clone().unwrap()
    }

    fn send(&self) -> Uuid {
        let out = self.dir.path().join("out.mp4");
        let spec = BridgeExportSpec {
            range_start_frame: 0,
            range_end_frame: 6,
            ..BridgeExportSpec::default()
        };
        let job = self
            .sender()
            .send(
                &self.comp,
                "W",
                &spec,
                &out.to_string_lossy(),
                job::Lands::Sender,
            )
            .unwrap();
        job.parse().unwrap()
    }

    /// Send `N` jobs that make the worker take the first clip. The sender is
    /// away until it has worked out their files, and the clip then goes
    /// where the worker won't find it at the sender's place, as it would on
    /// one computer. [`Rig::put_back`] puts it back.
    fn send_unseen<const N: usize>(&self) -> [Uuid; N] {
        let sender = self.sender();
        listed(&sender, "S", "W", false);
        let jobs: [Uuid; N] = std::array::from_fn(|_| self.send());
        until("the files are worked out", || {
            let done = |j: &Uuid| sender.job(*j).is_some_and(|j| !j.manifest.hash.is_empty());
            jobs.iter().all(done)
        });
        let moved = self.dir.path().join("moved.mp4");
        std::fs::rename(self.dir.path().join("clip.mp4"), &moved).unwrap();
        for held in sender.holding.lock().unwrap().values_mut() {
            let mut files = (**held).clone();
            for (path, _) in files.values_mut() {
                if path.file_name() == Some("clip.mp4".as_ref()) {
                    path.clone_from(&moved);
                }
            }
            *held = Arc::new(files);
        }
        listed(&sender, "S", "W", true);
        jobs
    }

    fn put_back(&self) {
        let path = self.dir.path();
        std::fs::rename(path.join("moved.mp4"), path.join("clip.mp4")).unwrap();
    }

    fn stage(&self, of: &Arc<Remote>, job: Uuid) -> Stage {
        of.job(job).map_or(Stage::Checking, |j| j.stage)
    }

    /// Hold the worker's item in the queue once it has one, so nothing here
    /// starts an export.
    fn hold_item(&self, job: Uuid) -> u32 {
        let worker = self.worker();
        until("the worker takes the job", || {
            worker.job(job).is_some_and(|j| j.item != 0)
        });
        let item = worker.job(job).unwrap().item;
        crate::export::queue_pause(item, true);
        item
    }
}

fn computer(root: &Path, me: &str, other: &str, takes: bool) -> Arc<Remote> {
    let remote = Remote::start(root.to_path_buf());
    *remote.account.lock().unwrap() = "account".into();
    remote.takes.store(takes, Ordering::Relaxed);
    listed(&remote, me, other, true);
    remote
}

fn listed(remote: &Remote, me: &str, other: &str, online: bool) {
    remote.hear(&serde_json::json!({
        "type": "computers",
        "computers": [
            { "id": me, "me": true, "online": true },
            { "id": other, "name": other, "online": online, "takes": true, "near": true,
              "key": "ab".repeat(32) },
        ],
    }));
}

fn wire(from: &Arc<Remote>, me: &str, to: &Slot, heard: Option<Heard>) {
    let (to, me) = (to.clone(), me.to_owned());
    from.set_outbox(Box::new(move |say: BridgeRemoteSay| {
        if let Some(heard) = &heard {
            heard.lock().unwrap().push(say.clone());
        }
        let Some(to) = to.lock().unwrap().clone() else {
            return;
        };
        if say.reply {
            to.reply(&say.id, &say.body, &say.error);
        } else {
            to.command(&say.id, &me, &say.body);
        }
    }));
}

fn rig(takes: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("clip.mp4"), dir.path().join("second.mp4"));
    clip(&first, 30, 1);
    clip(&second, 6, 2);
    let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Scene".into(), None).unwrap();
    for file in [&first, &second] {
        let placed = project
            .import_footage(file.to_string_lossy().into_owned())
            .unwrap();
        comp.add_footage_layer(&placed, false, None, None).unwrap();
    }
    let (sender, worker): (Slot, Slot) = (Arc::default(), Arc::default());
    let s = computer(&dir.path().join("sender"), "S", "W", true);
    let w = computer(&dir.path().join("worker"), "W", "S", takes);
    let said_by_worker = Heard::default();
    wire(&s, "S", &worker, None);
    wire(&w, "W", &sender, Some(said_by_worker.clone()));
    *sender.lock().unwrap() = Some(s);
    *worker.lock().unwrap() = Some(w);
    Rig {
        dir,
        sender,
        worker,
        said_by_worker,
        project,
        comp,
        second,
    }
}

#[test]
fn a_job_sends_only_what_the_worker_lacks() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(true);
    let worker = rig.worker();
    let hash = |path: &Path| files::hash_file(path, &|| false, &mut |_| {}).unwrap();
    let kept = files::stored(&worker.root, &hash(&rig.second), "second.mp4");
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::copy(&rig.second, &kept).unwrap();

    let [job, twin] = rig.send_unseen::<2>();
    let clip = rig.dir.path().join("moved.mp4");
    let items = [rig.hold_item(job), rig.hold_item(twin)];
    until("the worker has every file", || {
        rig.stage(&worker, job) == Stage::Queued && rig.stage(&worker, twin) == Stage::Queued
    });

    let first = std::fs::metadata(&clip).unwrap().len();
    let wanted = [hash(&clip), hash(&rig.second)];
    for (job, item) in [job, twin].into_iter().zip(items) {
        assert!([0, first].contains(&worker.job(job).unwrap().size));
        let folder = job::folder(&worker.root, job);
        let order = std::fs::read(folder.join("job.json")).unwrap();
        let order: Value = serde_json::from_slice(&order).unwrap();
        let references = order["references"].as_object().unwrap();
        let mut laid: Vec<String> = references
            .values()
            .map(|path| {
                let path = Path::new(path.as_str().unwrap());
                assert!(path.starts_with(&folder), "{path:?}");
                hash(path)
            })
            .collect();
        laid.sort();
        let mut expected = wanted.to_vec();
        expected.sort();
        assert_eq!(laid, expected, "the files laid out are the ones sent");
        let row = crate::export::queue_list()
            .into_iter()
            .find(|r| r.id == item)
            .unwrap();
        assert_eq!(row.job, Some(job));
        assert!(matches!(row.state, crate::export::QueueRowState::Waiting));
    }
    assert!(files::in_store(&worker.root, &wanted[0], first).is_some());
    until("the sender hears so", || {
        rig.stage(&rig.sender(), job) == Stage::Queued
    });
    for item in items {
        crate::export::queue_remove(item);
    }
}

/// The whole of it: the worker's own `lumit-cli` exports the job and the
/// file comes back to where the sender asked for it, as big as the same
/// export made here. It needs a graphics card and the command line built:
/// `cargo build -p lumit-cli -j 6`, then
/// `cargo test -p lumit_bridge --lib remote::tests::a_job_comes_back -- --ignored`.
#[test]
#[ignore = "runs a real export in lumit-cli"]
fn a_job_comes_back_as_the_same_file() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(true);
    let sender = rig.sender();
    let job = rig.send();
    until("the file comes back", || {
        let stage = rig.stage(&sender, job);
        assert!(
            !matches!(stage, Stage::Failed | Stage::Cancelled),
            "{:?}",
            sender.job(job)
        );
        stage == Stage::Done
    });
    let landed = PathBuf::from(sender.job(job).unwrap().path);
    assert_eq!(landed, rig.dir.path().join("out.mp4"));

    let here = rig.dir.path().join("here.mp4");
    let doc = {
        let state = rig.comp.project().unwrap();
        let state = state.read().unwrap();
        state.store.snapshot()
    };
    let spec = BridgeExportSpec {
        range_start_frame: 0,
        range_end_frame: 6,
        ..BridgeExportSpec::default()
    };
    let id = crate::export::queue_add(
        doc,
        rig.comp.id,
        "Scene".into(),
        &spec,
        &here.to_string_lossy(),
        true,
    )
    .unwrap();
    until("the export here is done", || {
        let rows = crate::export::queue_list();
        let row = rows.iter().find(|r| r.id == id).unwrap();
        assert!(
            !matches!(row.state, crate::export::QueueRowState::Failed(_)),
            "{row:?}"
        );
        matches!(row.state, crate::export::QueueRowState::Done { .. })
    });
    let size = |p: &Path| std::fs::metadata(p).unwrap().len();
    assert_eq!(size(&landed), size(&here));
    let worker = rig.worker();
    until("the worker hears it landed", || {
        rig.stage(&worker, job) == Stage::Done
    });
}

fn left(worker: &Remote, job: Uuid) -> Vec<String> {
    let folder = job::folder(&worker.root, job);
    let names = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let names = names.map(|e| e.file_name().to_string_lossy().into_owned());
    names.filter(|n| n != "record.json").collect()
}

/// A cancel from the sender while files move, and from the worker's queue
/// while the job waits there, ends the job on both computers. A row removed
/// once done is no cancel: the file still comes back.
#[test]
fn a_cancel_on_either_computer_ends_the_job_on_both() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(true);
    let (sender, worker) = (rig.sender(), rig.worker());
    // Slow, so the cancel comes while the files move.
    crate::footage::LIMITS.set(0, 64 << 10);
    let [job] = rig.send_unseen();
    rig.hold_item(job);
    until("files move", || {
        worker.job(job).is_some_and(|j| j.bytes > 0)
    });
    sender.cancel_here(job, true);
    until("both have cancelled", || {
        rig.stage(&sender, job) == Stage::Cancelled && rig.stage(&worker, job) == Stage::Cancelled
    });
    until("the links stop", || {
        sender.link(job).is_none() && worker.link(job).is_none()
    });
    until("the worker's folder is empty", || {
        left(&worker, job).is_empty()
    });

    crate::footage::LIMITS.set(0, 0);
    rig.put_back();
    let job = rig.send();
    let item = rig.hold_item(job);
    until("the job waits in the queue", || {
        rig.stage(&worker, job) == Stage::Queued
    });
    crate::export::queue_cancel(item);
    until("both have cancelled", || {
        rig.stage(&sender, job) == Stage::Cancelled && rig.stage(&worker, job) == Stage::Cancelled
    });
    until("the worker's folder is empty", || {
        left(&worker, job).is_empty()
    });

    let job = rig.send();
    let item = rig.hold_item(job);
    until("the job waits in the queue", || {
        rig.stage(&worker, job) == Stage::Queued
    });
    std::fs::write(worker.job(job).unwrap().path, b"exported").unwrap();
    crate::export::queue_done_for_test(item);
    crate::export::queue_remove(item);
    until("the file comes back", || {
        let stage = rig.stage(&sender, job);
        assert_ne!(stage, Stage::Cancelled, "a removed row cancelled the job");
        stage == Stage::Done
    });
    let landed = std::fs::read(sender.job(job).unwrap().path).unwrap();
    assert_eq!(landed, b"exported");
}

#[test]
fn a_job_carries_on_after_the_sender_starts_again() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(true);
    let worker = rig.worker();
    crate::footage::LIMITS.set(0, 64 << 10);
    let [job] = rig.send_unseen();
    let item = rig.hold_item(job);
    until("files move", || {
        worker.job(job).is_some_and(|j| j.bytes > 0)
    });
    let gone = rig.sender.lock().unwrap().take().unwrap();
    gone.write_down();
    gone.shut();
    drop(gone);
    std::thread::sleep(Duration::from_millis(500));
    crate::footage::LIMITS.set(0, 0);
    rig.put_back();
    let back = computer(&rig.dir.path().join("sender"), "S", "W", true);
    wire(&back, "S", &rig.worker, None);
    *rig.sender.lock().unwrap() = Some(back.clone());
    assert!(back
        .job(job)
        .is_some_and(|j| j.accepted && !j.stage.ended()));
    until("the worker has every file", || {
        rig.stage(&worker, job) == Stage::Queued
    });
    let hash = |path: &Path| files::hash_file(path, &|| false, &mut |_| {}).unwrap();
    let clip = hash(&rig.dir.path().join("clip.mp4"));
    assert!(files::in_store(
        &worker.root,
        &clip,
        std::fs::metadata(rig.dir.path().join("clip.mp4"))
            .unwrap()
            .len()
    )
    .is_some());
    until("the sender hears so", || {
        rig.stage(&back, job) == Stage::Queued
    });
    crate::export::queue_remove(item);
}

#[test]
fn a_worker_refuses_what_it_cannot_take() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(false);
    let sender = rig.sender();
    let job = rig.send();
    until("the offer is refused", || {
        rig.stage(&sender, job) == Stage::Failed
    });
    assert_eq!(sender.job(job).unwrap().error, "turned_off");

    let worker = rig.worker();
    worker.takes.store(true, Ordering::Relaxed);
    let offer = serde_json::json!({
        "lumit": "remote-offer", "job": Uuid::now_v7(), "key": "cd".repeat(32),
        "schema": "99.0.0", "needs": {}, "bytes": 1,
    });
    worker.command("asked", "S", &offer.to_string());
    until("the offer is answered", || {
        rig.said_by_worker
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.id == "asked" && s.reply)
    });
    let said = rig.said_by_worker.lock().unwrap();
    let answer = said.iter().find(|s| s.id == "asked").unwrap();
    assert_eq!(answer.error, "too_old");
}

#[test]
fn an_export_sent_away_takes_the_sound_and_the_models_it_uses() {
    use lumit_core::model::{Document, LayerKind, ProjectItem};
    let mut doc = Document::new();
    let items: Vec<Uuid> = ["shot.mp4", "song.wav", "ship.glb", "idle.mp4"]
        .into_iter()
        .map(|name| {
            let id = Uuid::now_v7();
            let item = serde_json::json!({
                "id": id, "name": name, "media": { "relative_path": name }
            });
            doc.items
                .push(ProjectItem::Footage(serde_json::from_value(item).unwrap()));
            id
        })
        .collect();
    let (id, made) = crate::edits::new_comp_ops(
        &doc,
        crate::edits::CompSettings {
            name: "Scene".into(),
            width: 64,
            height: 64,
            frame_rate: lumit_core::time::FrameRate::new(30, 1).unwrap(),
            duration: lumit_core::time::Duration(lumit_core::time::Rational::ONE),
            background: [0.0; 4],
            shutter_angle: 180.0,
            motion_blur_samples: 16,
            motion_blur_limit: 128,
        },
        None,
    );
    for op in made {
        lumit_core::ops::apply(&mut doc, &op).unwrap();
    }
    let comp = doc.comp_mut(id).unwrap();
    let reach = comp.duration.0;
    let layer = |kind| {
        let place = lumit_core::model::TransformGroup::default();
        crate::edits::base_layer("Layer".into(), kind, reach, place)
    };
    let shot = layer(LayerKind::Footage { item: items[0] });
    let mut song = layer(LayerKind::Footage { item: items[1] });
    song.audio_only = true;
    let ship = layer(LayerKind::Model {
        item: items[2],
        settings: Default::default(),
    });
    comp.layers = vec![shot, song, ship];

    let sent: Vec<Uuid> = files::trimmed(&doc, id)
        .items
        .iter()
        .filter(|item| matches!(item, ProjectItem::Footage(_)))
        .map(ProjectItem::id)
        .collect();
    assert_eq!(sent, items[..3]);
    assert_eq!(crate::footage::lacking(&doc, id), items[..3]);
}

#[test]
fn a_file_named_on_another_computer_gets_a_name_this_one_can_write() {
    let dir = tempfile::tempdir().unwrap();
    let sent = dir.path().join("sent");
    std::fs::write(&sent, b"a clip").unwrap();
    let hash = "ab".repeat(32);
    let name = "4:5 \"final\"?.mov";
    assert!(files::keep(dir.path(), &hash, 6, name, &sent));
    let kept = files::in_store(dir.path(), &hash, 6).unwrap();
    let to = dir
        .path()
        .join(files::inside(&format!("take*1/{name}")).unwrap());
    assert!(files::place(&kept, &to));
    assert_eq!(std::fs::read(&to).unwrap(), b"a clip");
    assert!(files::inside("../out.mov").is_none());
}

#[test]
fn a_check_ends_when_its_computer_leaves_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let remote = computer(dir.path(), "one", "two", true);
    let what = room::For::Check {
        comp: Uuid::now_v7(),
        revision: 1,
    };
    remote.say("two", serde_json::json!({}), what.clone());
    assert!(remote.asking(&what));
    listed(&remote, "one", "three", true);
    remote.resay();
    assert!(!remote.asking(&what), "it is still waiting for an answer");
}

#[test]
fn a_computer_is_asked_again_once_it_has_changed() {
    let dir = tempfile::tempdir().unwrap();
    let remote = computer(dir.path(), "one", "two", true);
    let comp = Uuid::now_v7();
    let old = serde_json::json!({ "lacks": { "too_old": "9.0.0" } });
    let known = || !remote.fits.lock().unwrap().is_empty();
    remote.checked("two", comp, 1, Some(&old), "");
    listed(&remote, "one", "two", true);
    assert!(known());
    listed(&remote, "one", "two", false);
    assert!(!known(), "it still has the answer from before");
}

#[test]
fn a_job_moves_before_its_files_are_worked_out() {
    let _queue = crate::api::tests::export_queue_test();
    let rig = rig(true);
    let sender = rig.sender();
    listed(&sender, "S", "W", false);
    let job = rig.send();
    until("the files are worked out", || {
        sender.job(job).is_some_and(|j| !j.manifest.hash.is_empty())
    });
    std::fs::remove_file(job::folder(&sender.root, job).join("manifest.json")).unwrap();
    let moved: Uuid = sender.move_to(job, "W").unwrap().parse().unwrap();
    until("the moved job has its files", || {
        assert_ne!(rig.stage(&sender, moved), Stage::Failed);
        sender
            .job(moved)
            .is_some_and(|j| !j.manifest.hash.is_empty())
    });
    assert!(sender.job(job).is_none());
}
