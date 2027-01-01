//! The planes job, the `planes/` tier and the store, asserted against a
//! **synthetic clip and a model the test wrote down** (docs/impl/addons.md §11
//! test 6).
//!
//! No runtime, no pack and no asset: the frames arrive through [`RotoFrames`],
//! which is the seam the tracking and roto tiers already have, and the model
//! arrives through [`PlaneModel`], which is why every claim below is an
//! assertion on a CI runner that has never seen an addon.

use super::worker::report;
use super::*;
use lumit_core::model::{EffectParam, EffectValue, FileParam};

const W: u32 = 32;
const H: u32 = 24;
/// What the written-down model answers at, which is deliberately **not** the
/// frame's own raster: a depth model answers at its own size and the record has
/// to carry that rather than the clip's.
const PW: u32 = 14;
const PH: u32 = 14;

/// A clip of `frames` frames, each a flat picture whose brightness is the frame
/// number, so a run that reads the wrong frame cannot pass.
struct Clip {
    frames: usize,
}

impl RotoFrames for Clip {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, W, H, 24.0)
    }

    fn rgba(&mut self, n: usize) -> Option<Vec<u8>> {
        if n >= self.frames {
            return None;
        }
        let v = (n * 10) as u8;
        Some(
            (0..(W as usize) * (H as usize))
                .flat_map(|_| [v, v, v, 255u8])
                .collect(),
        )
    }
}

/// A model whose answer is a written-down function of the frame it was handed,
/// so two runs are the same bytes and a frame's record can be checked against
/// the frame it came from.
struct Written {
    reads: usize,
}

impl PlaneModel for Written {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure> {
        assert_eq!((w, h), (W, H), "the model was handed the wrong raster");
        self.reads += 1;
        let seed = u16::from(rgba.first().copied().unwrap_or(0)) * 257;
        let mut data = Vec::with_capacity((PW as usize) * (PH as usize) * 2);
        for i in 0..(PW as usize) * (PH as usize) {
            let v = seed.wrapping_add(i as u16);
            data.extend_from_slice(&v.to_le_bytes());
        }
        Ok(PlaneOut {
            width: PW,
            height: PH,
            kind: PlaneKind::Depth,
            data,
        })
    }

    fn made_with(&self) -> String {
        "Written; depth-test 1.0; ONNX Runtime none".into()
    }
}

/// A matte model whose coverage is a box in the middle of the frame, filled
/// with the frame's own brightness, so a run that boxed the wrong rows or kept
/// the wrong frame cannot pass. At the frame's own raster, which is where a
/// matte model answers.
struct Cut {
    reads: usize,
}

const BOX: [u32; 4] = [W / 4, H / 4, W / 2, H / 2];

impl PlaneModel for Cut {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure> {
        assert_eq!((w, h), (W, H), "the model was handed the wrong raster");
        self.reads += 1;
        let value = rgba.first().copied().unwrap_or(0).max(1);
        let mut data = vec![0u8; (w as usize) * (h as usize)];
        let [bx, by, bw, bh] = BOX;
        for y in by..by + bh {
            for x in bx..bx + bw {
                data[(y * w + x) as usize] = value;
            }
        }
        Ok(PlaneOut {
            width: w,
            height: h,
            kind: PlaneKind::Matte,
            data,
        })
    }

    fn made_with(&self) -> String {
        "Written; rvm-test 1.0; ONNX Runtime none".into()
    }
}

struct Refuses;

impl PlaneModel for Refuses {
    fn run(&mut self, _rgba: &[u8], _w: u32, _h: u32) -> Result<PlaneOut, PlaneFailure> {
        Err(PlaneFailure::ModelFailed)
    }

    fn made_with(&self) -> String {
        String::new()
    }
}

/// Tests share one process-wide cache override and one running slot, so they
/// take a lock rather than racing each other.
fn serially() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

fn settings() -> PlaneSettings {
    PlaneSettings {
        task: PlaneTask::Depth,
        arch: 0,
        identity: [7u8; 32],
        provider: 1,
        downsample: 0,
    }
}

fn fingerprint() -> Fingerprint {
    Fingerprint {
        size: 4096,
        head_tail_hash: "planes-test".into(),
        mtime_secs: 0,
    }
}

fn job(frames: usize) -> PlaneJob {
    PlaneJob {
        instance: Uuid::from_u128(11),
        key: Some(PlaneKey::new(&fingerprint(), settings())),
        settings: settings(),
        open: Box::new(move || Some(Box::new(Clip { frames }) as Box<dyn RotoFrames>)),
        analyse: true,
        owns_slot: false,
        stop_after: None,
        range: None,
        folder: None,
    }
}

#[test]
fn an_analysis_reads_the_clip_and_files_a_plane_a_frame() {
    let _guard = serially();
    set_test_cache_dir(None);
    let seen = std::sync::Mutex::new(Vec::new());
    let mut model = Written { reads: 0 };
    let (run, ended) = analyse(job(5), None, &mut model, &never(), &|step| {
        if let Ok(mut seen) = seen.lock() {
            seen.push(step);
        }
    })
    .expect("a run");

    assert_eq!(ended, None);
    assert_eq!(model.reads, 5, "one model run a frame");
    assert_eq!((run.first_frame, run.last_frame), (0, 4));
    assert_eq!(run.clip_frames, 5);
    assert!(!run.is_partial(), "the whole clip was read");
    assert_eq!(
        run.provider(),
        "Written",
        "the provenance names its provider"
    );

    let steps = seen.lock().expect("the log").clone();
    assert_eq!(
        steps,
        (0..=5)
            .map(|done| Progress::Solving { done, total: 5 })
            .collect::<Vec<_>>(),
        "the reading the card polls walks the clip"
    );

    for frame in 0..5 {
        let (w, h, kind, data) = run.plane(frame).expect("a plane a frame");
        assert_eq!((w, h), (PW, PH), "the model's own raster, not the clip's");
        assert_eq!(kind, PlaneKind::Depth);
        assert_eq!(data.len(), (PW as usize) * (PH as usize) * 2);
        let expect = u16::from((frame * 10) as u8) * 257;
        assert_eq!(
            u16::from_le_bytes([data[0], data[1]]),
            expect,
            "frame {frame} kept another frame's plane"
        );
    }
}

#[test]
fn a_cancel_keeps_the_prefix_it_finished() {
    let _guard = serially();
    set_test_cache_dir(None);
    let stop = AtomicBool::new(false);
    let mut model = Written { reads: 0 };
    let (run, ended) = analyse(job(9), None, &mut model, &stop, &|step| {
        if let Progress::Solving { done, .. } = step {
            if done >= 3 {
                stop.store(true, Ordering::Relaxed);
            }
        }
    })
    .expect("a run");

    assert_eq!(
        ended,
        Some(PlaneFailure::Cancelled),
        "the run says it was stopped"
    );
    assert_eq!((run.first_frame, run.last_frame), (0, 2));
    assert!(run.is_partial(), "and that it did not reach the end");
    assert_eq!(model.reads, 3, "nothing was read after the flag went up");
    for frame in 0..3 {
        assert!(run.plane(frame).is_some(), "frame {frame} was thrown away");
    }
    assert!(run.plane(3).is_none());
}

#[test]
fn a_planes_folder_is_a_whole_path() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let whole = dir.path().to_string_lossy().into_owned();
    for (named, used) in [("planes", false), (whole.as_str(), true)] {
        let mut fx =
            lumit_core::fx::builtins::instantiate(lumit_core::planes::DEPTH).expect("an effect");
        let folder = EffectValue::File(FileParam::single(named));
        fx.params.retain(|param| param.id != "folder");
        fx.params.push(EffectParam::new("folder", folder));
        assert_eq!(folder_of(&fx).is_some(), used, "{named}");
    }
}

#[test]
fn a_span_fills_its_folder_and_a_wider_one_only_adds_to_it() {
    let _guard = serially();
    set_test_cache_dir(None);
    let dir = tempfile::tempdir().expect("a temp dir");
    let span = |first, last| PlaneJob {
        range: Some((first, last)),
        folder: Some(dir.path().to_path_buf()),
        ..job(6)
    };

    let mut model = Written { reads: 0 };
    let (narrow, _) = analyse(span(2, 3), None, &mut model, &never(), &|_| {}).expect("a run");
    assert_eq!(model.reads, 2, "only the span was read");
    assert_eq!((narrow.first_frame, narrow.last_frame), (2, 3));

    let mut model = Written { reads: 0 };
    let (wide, _) = analyse(span(1, 4), None, &mut model, &never(), &|_| {}).expect("a run");
    assert_eq!(model.reads, 2, "frames 2 and 3 came out of the folder");
    assert_eq!(
        wide.plane(2).map(|p| p.3),
        narrow.plane(2).map(|p| p.3),
        "a plane read back is the plane that was written"
    );
    for frame in 1..=4 {
        assert!(folder::png_path(dir.path(), PlaneKind::Depth, frame).exists());
    }
    assert!(!folder::png_path(dir.path(), PlaneKind::Depth, 0).exists());
}

#[test]
fn a_folder_answers_only_for_the_footage_and_model_that_filled_it() {
    let _guard = serially();
    set_test_cache_dir(None);
    let dir = tempfile::tempdir().expect("a temp dir");
    let reads = |key: PlaneKey| {
        let filed = PlaneJob {
            key: Some(key),
            folder: Some(dir.path().to_path_buf()),
            ..job(3)
        };
        let mut model = Written { reads: 0 };
        analyse(filed, None, &mut model, &never(), &|_| {}).expect("a run");
        model.reads
    };
    let first = PlaneKey::new(&fingerprint(), settings());
    let another_clip = Fingerprint {
        size: 5000,
        ..fingerprint()
    };
    let another_model = PlaneSettings {
        arch: 1,
        ..settings()
    };
    assert_eq!((reads(first), reads(first)), (3, 0));
    assert_eq!(reads(PlaneKey::new(&another_clip, settings())), 3);
    assert_eq!(reads(PlaneKey::new(&fingerprint(), another_model)), 3);

    let comp = PlaneKey::rendered(
        Uuid::nil(),
        Uuid::from_u128(1),
        Uuid::from_u128(2),
        settings(),
    );
    assert_eq!(
        (reads(comp), reads(comp)),
        (3, 3),
        "a comp may have changed"
    );
}

#[test]
fn projects_from_one_template_keep_their_own_analysis_of_a_comp() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let of = |project: u128| {
        let ids = [project, 1, 2].map(Uuid::from_u128);
        PlaneKey::rendered(ids[0], ids[1], ids[2], settings())
    };
    let (one, other) = (of(3), of(4));
    let found = || {
        let key = Some(one);
        filed::filed(dir.path(), &PlaneJob { key, ..job(4) })
    };
    let file = |key: PlaneKey| std::fs::write(dir.path().join(key.file_name()), b"").unwrap();
    file(other);
    assert_eq!(found(), None);
    let older = one.older().expect("a comp's");
    file(older);
    assert_eq!(found(), Some(older));
    file(one);
    file(older);
    assert_eq!(found(), Some(one));
}

#[test]
fn a_picture_in_the_folder_that_lumit_did_not_name_is_read_back() {
    let _guard = serially();
    set_test_cache_dir(None);
    let dir = tempfile::tempdir().expect("a temp dir");
    let filed = |key| PlaneJob {
        key,
        folder: Some(dir.path().to_path_buf()),
        ..job(2)
    };
    let mut model = Written { reads: 0 };
    analyse(filed(None), None, &mut model, &never(), &|_| {}).expect("a run");
    analyse(filed(job(2).key), None, &mut model, &never(), &|_| {}).expect("a run");
    assert_eq!(model.reads, 2);
}

/// The same job, asking for a matte instead: `arch` is the Model row, 0 for
/// Robust Video Matting and 1 for BiRefNet.
fn matte_job(frames: usize, arch: u32) -> PlaneJob {
    let settings = PlaneSettings {
        task: PlaneTask::Matte,
        arch,
        ..settings()
    };
    PlaneJob {
        key: Some(PlaneKey::new(&fingerprint(), settings)),
        settings,
        ..job(frames)
    }
}

#[test]
fn a_matte_is_boxed_on_the_way_in_and_whole_on_the_way_out() {
    let _guard = serially();
    set_test_cache_dir(None);
    let mut model = Cut { reads: 0 };
    let (run, ended) =
        analyse(matte_job(3, 0), None, &mut model, &never(), &|_| {}).expect("a run");
    assert_eq!(ended, None);
    assert_eq!(model.reads, 3, "one model run a frame");

    let boxed = &run.records[1];
    assert_eq!(boxed.bbox, BOX, "the box a matte is kept as");
    assert!(
        boxed.lz4.len() < (W as usize) * (H as usize),
        "a boxed, compressed matte is smaller than the plane it covers"
    );

    for frame in 0..3 {
        let (w, h, kind, plane) = run.plane(frame).expect("a matte a frame");
        assert_eq!((w, h), (W, H), "a matte is at the frame's own raster");
        assert_eq!(kind, PlaneKind::Matte);
        assert_eq!(plane.len(), (W as usize) * (H as usize), "one byte a pixel");
        let value = ((frame * 10) as u8).max(1);
        let [bx, by, _, _] = BOX;
        assert_eq!(
            plane[((by + 1) * W + bx + 1) as usize],
            value,
            "frame {frame} kept another frame's coverage"
        );
        assert_eq!(plane[0], 0, "and outside the box there is no subject");
        assert_eq!(plane[plane.len() - 1], 0);
    }
}

struct GivesUp(Cut, usize);

impl PlaneModel for GivesUp {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure> {
        if self.0.reads == self.1 {
            return Err(PlaneFailure::ModelFailed);
        }
        self.0.run(rgba, w, h)
    }

    fn made_with(&self) -> String {
        self.0.made_with()
    }
}

#[test]
fn two_layers_of_one_clip_keep_each_others_frames() {
    let _guard = serially();
    set_test_cache_dir(None);
    let span = |first, last| PlaneJob {
        range: Some((first, last)),
        ..matte_job(9, 0)
    };
    let read = |job, kept, most| {
        let mut model = GivesUp(Cut { reads: 0 }, most);
        analyse(job, kept, &mut model, &never(), &|_| {}).expect("a run")
    };
    let (first, _) = read(span(1, 3), None, 9);
    let (both, _) = read(span(6, 7), Some(first), 9);
    let has: Vec<i64> = both.records.iter().map(|r| r.frame).collect();
    assert_eq!(has, [1, 2, 3, 6, 7]);
}

#[test]
fn a_model_that_gives_up_part_way_keeps_what_it_read() {
    let _guard = serially();
    set_test_cache_dir(None);
    let mut model = GivesUp(Cut { reads: 0 }, 4);
    let (run, ended) =
        analyse(matte_job(9, 0), None, &mut model, &never(), &|_| {}).expect("the frames it read");
    assert_eq!(ended, Some(PlaneFailure::ModelFailed));
    assert_eq!((run.first_frame, run.last_frame), (0, 3));

    struct Interrupted(Clip);
    impl RotoFrames for Interrupted {
        fn info(&self) -> (usize, u32, u32, f64) {
            self.0.info()
        }

        fn rgba(&mut self, n: usize) -> Option<Vec<u8>> {
            (n < 4).then(|| self.0.rgba(n)).flatten()
        }
    }
    let interrupted = PlaneJob {
        open: Box::new(|| Some(Box::new(Interrupted(Clip { frames: 9 })))),
        ..matte_job(9, 0)
    };
    let (run, ended) = analyse(interrupted, None, &mut Cut { reads: 0 }, &never(), &|_| {})
        .expect("the frames it read");
    assert_eq!(ended, Some(PlaneFailure::Unreadable));
    assert_eq!((run.first_frame, run.last_frame), (0, 3));
}

#[test]
fn a_model_that_will_not_run_is_a_named_refusal() {
    let _guard = serially();
    set_test_cache_dir(None);
    assert_eq!(
        analyse(job(3), None, &mut Refuses, &never(), &|_| {}).unwrap_err(),
        PlaneFailure::ModelFailed
    );
    let empty = PlaneJob {
        open: Box::new(|| Some(Box::new(Clip { frames: 0 }) as Box<dyn RotoFrames>)),
        ..job(0)
    };
    assert_eq!(
        analyse(empty, None, &mut Written { reads: 0 }, &never(), &|_| {}).unwrap_err(),
        PlaneFailure::NoFrames
    );
    let offline = PlaneJob {
        open: Box::new(|| None),
        ..job(3)
    };
    assert_eq!(
        analyse(offline, None, &mut Written { reads: 0 }, &never(), &|_| {}).unwrap_err(),
        PlaneFailure::Unreadable
    );
}

#[test]
fn the_sidecar_round_trips_and_refuses_what_it_cannot_vouch_for() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let key = PlaneKey::new(&fingerprint(), settings());
    let (run, _) =
        analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {}).expect("a run");

    write_sidecar(dir.path(), key, &run);
    let read = read_sidecar(dir.path(), key).expect("the file reads back");
    assert_eq!((read.first_frame, read.last_frame), (0, 3));
    assert_eq!(read.made_with, run.made_with, "the provenance survives");
    assert_eq!(
        encode(key, &read).expect("bytes"),
        encode(key, &run).expect("bytes"),
        "a cache hit and the run it was made from are the same bytes"
    );

    let elsewhere = PlaneSettings {
        arch: 1,
        ..settings()
    };
    let other = PlaneKey::new(&fingerprint(), elsewhere);
    assert_ne!(other, key, "a settings change is a different name");
    assert!(read_sidecar(dir.path(), other).is_none());

    let path = dir.path().join(key.file_name());
    let mut bytes = std::fs::read(&path).expect("the file");
    bytes[7] = 0xff;
    bytes[8] = 0xff;
    assert!(decode(&bytes, key).is_none(), "a newer version is refused");
    assert!(decode(b"nothing of the sort", key).is_none());
    assert!(decode(&[], key).is_none());
    set_test_cache_dir(None);
}

#[test]
fn a_file_whose_sizes_do_not_hold_together_is_refused() {
    let _guard = serially();
    let key = PlaneKey::new(&fingerprint(), settings());
    let (run, _) =
        analyse(job(2), None, &mut Written { reads: 0 }, &never(), &|_| {}).expect("a run");
    let whole = encode(key, &run).expect("bytes");
    assert!(decode_any(&whole).is_some());
    let breaks: [fn(&mut Record); 8] = [
        |r| r.frames[0].width = u32::MAX,
        |r| r.frames[0].bbox = [1, 0, PW, PH],
        |r| {
            let side = 4096;
            r.frames[0].width = side;
            r.frames[0].height = side;
            r.frames[0].bbox = [0, 0, side, side];
            r.frames[0].lz4[..4].copy_from_slice(&(side * side * 2).to_le_bytes());
        },
        |r| {
            let side = 32_768;
            r.frames[0] = FrameRecord {
                kind: PlaneKind::Matte,
                width: side,
                height: side,
                bbox: [0; 4],
                lz4: Vec::new(),
                ..r.frames[0].clone()
            };
        },
        |r| r.frames[0].lz4[..4].copy_from_slice(&u32::MAX.to_le_bytes()),
        |r| r.frames[0].lz4.clear(),
        |r| r.frames.swap(0, 1),
        |r| r.fps = f64::NAN,
    ];
    for (at, spoil) in breaks.iter().enumerate() {
        let mut record = decode_any(&whole).expect("a record");
        spoil(&mut record);
        let body = bincode::serialize(&record).expect("bytes");
        let bytes = sidecar::frame(MAGIC, FORMAT_VERSION, &body);
        assert!(decode_any(&bytes).is_none(), "change {at}");
    }

    let mut data = vec![0; (PW * PH) as usize];
    let empty = PlaneOut {
        kind: PlaneKind::Matte,
        width: PW,
        height: PH,
        data: data.clone(),
    };
    data[PW as usize + 1] = 200;
    let boxed = PlaneOut {
        data,
        ..empty.clone()
    };
    let mattes = run_from_planes(0.0, 2, "test", &[(0, empty), (1, boxed)]).expect("a run");
    let bytes = encode(key, &mattes).expect("bytes");
    assert_eq!(decode_any(&bytes).map(|r| r.frames.len()), Some(2));
    for bbox in [[PW, 1, 1, 1], [1, PH, 1, 1], [u32::MAX, 1, 1, 1], [0; 4]] {
        let mut record = decode_any(&bytes).expect("a record");
        record.frames[1].bbox = bbox;
        let body = bincode::serialize(&record).expect("bytes");
        let spoiled = sidecar::frame(MAGIC, FORMAT_VERSION, &body);
        assert!(decode_any(&spoiled).is_none(), "{bbox:?}");
    }
}

#[test]
fn an_analysis_filed_under_the_other_provider_is_found() {
    let _guard = serially();
    let Some(other) = settings().on_the_other_provider() else {
        return;
    };
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let (made, _) =
        analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {}).expect("a run");
    write_sidecar(dir.path(), PlaneKey::new(&fingerprint(), other), &made);

    let warm = PlaneJob {
        instance: Uuid::from_u128(199),
        analyse: false,
        ..job(4)
    };
    run(warm, &never());
    let found = analysed(Uuid::from_u128(199)).map(|run| run.last_frame);
    set_test_cache_dir(None);
    assert_eq!(found, Some(3));
}

#[test]
fn closing_a_project_lets_go_of_what_its_clips_were_read_for() {
    use lumit_core::model::{LayerKind, ProjectItem};
    use lumit_core::time::Rational;
    let _guard = serially();
    set_test_cache_dir(None);
    let (doc, mut comp, item) = project(0, true);
    let layer = &mut comp.layers[0];
    let (from, to) = (Rational::ZERO, Rational::new(4, 1).expect("a duration"));
    let plays = ClipSource::Footage(item);
    let mut clip = lumit_core::sequence::Clip::new(plays, from, to, from, to);
    clip.effects = std::mem::take(&mut layer.effects);
    let instance = clip.effects[0].id;
    let mut other = clip.effects[0].clone();
    other.id = Uuid::now_v7();
    let on_layer = other.id;
    layer.effects.push(other);
    layer.kind = LayerKind::Sequence {
        clips: vec![clip].into(),
    };
    let mut doc = Document::clone(&doc);
    doc.items.pop();
    doc.items.push(ProjectItem::Composition(comp.into()));

    let (run, _) =
        analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {}).expect("a run");
    let run = Arc::new(run);
    let weak = Arc::downgrade(&run);
    publish(on_layer, run.clone());
    publish(instance, run);
    let first = crate::retained::ExportAnalyses::new(&doc);
    let second = crate::retained::ExportAnalyses::new(&doc);
    forget(&owned_ids(&doc));
    assert!(analysed(on_layer).is_none());
    assert!(analysed(instance).is_none());
    first.with(|| assert!(analysed(instance).is_some()));
    drop(first);
    clear();
    second.with(|| assert!(analysed(on_layer).is_some()));
    drop(second);
    assert!(weak.upgrade().is_none());
}

#[test]
fn closing_stops_an_unfinished_depth_analysis() {
    let _guard = serially();
    let instance = Uuid::now_v7();
    let flag = Arc::new(AtomicBool::new(false));
    jobs().lock().unwrap().running = Some((instance, flag.clone()));
    report(instance, Progress::Queued);
    forget(&[instance]);
    assert!(flag.load(Ordering::Relaxed));
    let (run, _) = analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {}).unwrap();
    worker::store(instance, Arc::new(run), true, &flag);
    finish(instance, Some(Progress::Done), true);
    assert!(analysed(instance).is_none());
    assert!(progress(instance).is_none());
}

#[test]
fn a_retry_cannot_end_the_reading_it_is_waiting_for() {
    let _guard = serially();
    let job = job(4);
    let instance = job.instance;
    let flag = Arc::new(AtomicBool::new(false));
    jobs().lock().unwrap().running = Some((instance, flag.clone()));
    let step = Progress::Solving { done: 1, total: 4 };
    report(instance, step.clone());
    cancel(instance);
    assert!(flag.load(Ordering::Relaxed));
    assert_eq!(request(job), Requested::Refused(PlaneFailure::Busy));
    note_refusal(instance, PlaneFailure::Busy);
    assert_eq!(progress(instance), Some(step));
    finish(instance, Some(Progress::Done), true);
    cancel(instance);
    assert_eq!(progress(instance), Some(Progress::Done));
    clear();
}

#[test]
fn a_project_reopened_while_its_analysis_stops_reads_the_one_on_disk() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let (made, _) = analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {}).unwrap();
    write_sidecar(dir.path(), PlaneKey::new(&fingerprint(), settings()), &made);
    let instance = Uuid::now_v7();
    let running = Some((instance, Arc::new(AtomicBool::new(true))));
    jobs().lock().unwrap().running = running;
    warm(vec![PlaneJob { instance, ..job(4) }]);
    std::thread::sleep(std::time::Duration::from_millis(200));
    finish(instance, None, true);
    for _ in 0..500 {
        if analysed(instance).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(analysed(instance).is_some());
    forget(&[instance]);
    set_test_cache_dir(None);
}

#[test]
fn copies_of_an_effect_hold_one_analysis_between_them() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    set_test_cache_dir(Some(dir.path().to_path_buf()));
    let key = PlaneKey::new(&fingerprint(), settings());
    let file = |frames| {
        let mut model = Written { reads: 0 };
        let (made, _) = analyse(job(frames), None, &mut model, &never(), &|_| {}).expect("a run");
        write_sidecar(dir.path(), key, &made);
    };
    let ids = [301, 302, 303, 304].map(Uuid::from_u128);
    let read = |instance, analyse| {
        let copy = PlaneJob {
            instance,
            analyse,
            ..job(4)
        };
        run(copy, &never());
        analysed(instance).expect("a run")
    };

    file(4);
    let (first, second) = (read(ids[0], false), read(ids[1], true));
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(steady::of(ids[0], 2), steady::of(ids[1], 2));

    let path = dir.path().join(key.file_name());
    let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    assert!(shared::read(dir.path(), key).is_none());

    file(6);
    let (third, fourth) = (read(ids[2], false), read(ids[3], false));
    assert!(Arc::ptr_eq(&third, &fourth));
    assert_eq!((first.last_frame, third.last_frame), (3, 5));
    assert_eq!(content(ids[0]), Some(first.content));

    forget(&ids);
    set_test_cache_dir(None);
}

fn project(
    model: u32,
    with_depth: bool,
) -> (
    std::sync::Arc<lumit_core::model::Document>,
    lumit_core::model::Composition,
    Uuid,
) {
    use lumit_core::model::{
        Composition, Document, FootageItem, Layer, LayerKind, LinearColour, MediaRef, ProjectItem,
        Switches, TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};

    let item = Uuid::from_u128(41);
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

    let mut effects = Vec::new();
    if with_depth {
        let mut depth =
            lumit_core::fx::builtins::instantiate(lumit_core::planes::DEPTH).expect("a built-in");
        depth.id = Uuid::from_u128(42);
        depth.params.push(EffectParam::new(
            "model",
            lumit_core::model::EffectValue::Choice(model),
        ));
        effects.push(depth);
    }

    let layer = Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::from_u128(43),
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
        effects,
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    };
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
        id: Uuid::from_u128(44),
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

/// **An analysis landing renames the frames it changes** (§13's "the frame key
/// is the easiest thing to forget", the other half of the test above).
///
/// Nothing else in a frame's name moves when a run is published: the document
/// is untouched and the installed pack is the one it always was. Without the
/// store's own turn in the key, every frame looked at during the minutes an
/// analysis took would be served back with no depth in it, for as long as the
/// cache held it.
#[test]
fn a_landed_analysis_renames_the_frames_and_forgetting_it_renames_them_again() {
    let _guard = serially();
    clear();
    let (doc, comp, item) = project(0, true);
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
    let key = |frame: usize| {
        crate::cache::frame_key(&doc, &comp, frame, quality, &probes).expect("a named frame")
    };

    let before = key(0);
    assert_eq!(before, key(0), "the same document twice is the same name");

    let instance = Uuid::from_u128(42);
    let (run, _) = analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {})
        .expect("a run to publish");
    publish(instance, run);
    let after = key(0);
    assert_ne!(before, after, "the frame kept its name across an analysis");

    // The same planes published again are the same name, which is what a
    // project reopened tomorrow does: the name is taken off what the run holds
    // rather than counted, and the disk tier keeps a frame across restarts.
    let (same, _) = analyse(job(4), None, &mut Written { reads: 0 }, &never(), &|_| {})
        .expect("the same run again");
    publish(instance, same);
    assert_eq!(after, key(0), "the same analysis twice is two names");

    forget(&[instance]);
    assert_eq!(
        before,
        key(0),
        "dropping the analysis did not name the frames back"
    );
    clear();
}

/// **A machine with the model wears no badge, and one without it says which
/// addon is missing** (§11 test 8).
///
/// Both endings are written down here rather than left to whatever the machine
/// running the suite happens to have installed, which is the half a real
/// machine can never assert.
#[test]
fn the_badge_names_what_is_missing_and_says_nothing_when_it_is_not() {
    let _guard = serially();
    let dir = tempfile::tempdir().expect("a temp dir");
    let root = dir.path();
    lumit_ml::store::with_dir(Some(root.to_path_buf()));

    let depth =
        lumit_core::fx::builtins::instantiate(lumit_core::planes::DEPTH).expect("a built-in");

    assert_eq!(refusal_for(&depth), Some(PlaneFailure::RuntimeMissing));
    assert_eq!(
        addon_missing(&depth).as_deref(),
        Some(lumit_ml::runtime::RUNTIME_ID)
    );

    let library = lumit_ml::runtime::LIBRARY;
    an_addon(root, "runtime", &a_runtime_manifest(library), &[library]);
    assert_eq!(lumit_ml::store::scan().len(), 1, "the runtime is installed");
    assert_eq!(refusal_for(&depth), Some(PlaneFailure::PackMissing));
    assert_eq!(
        addon_missing(&depth).as_deref(),
        Some(lumit_core::fx::effects::depth::model_pack(0))
    );

    an_addon(
        root,
        "depth-anything-v2-small",
        &a_depth_manifest(),
        &["model.onnx"],
    );
    assert_eq!(lumit_ml::store::scan().len(), 2, "and the pack beside it");
    assert_eq!(refusal_for(&depth), None);
    assert_eq!(addon_missing(&depth), None);

    lumit_ml::store::with_dir(None);
}

/// How long each file an addon written here is: the store checks that a listed
/// file is there and is the length the manifest says, so a dozen bytes of
/// nothing is a working install.
const ADDON_FILE_BYTES: usize = 12;

fn an_addon(root: &Path, id: &str, manifest: &str, files: &[&str]) {
    let home = root.join(id);
    std::fs::create_dir_all(&home).expect("the addon's folder");
    std::fs::write(home.join(lumit_ml::store::MANIFEST_FILE), manifest).expect("the manifest");
    for name in files {
        std::fs::write(home.join(name), vec![0u8; ADDON_FILE_BYTES]).expect("a listed file");
    }
}

fn a_runtime_manifest(library: &str) -> String {
    let digest = "0000000000000000000000000000000000000000000000000000000000000003";
    let bytes = ADDON_FILE_BYTES;
    format!(
        r#"{{"format":1,"id":"runtime","kind":"runtime","name":"Model runtime",
           "version":"1.24.4","licence":"MIT","platforms":{{"any":{{"downloads":[
             {{"url":"https://example.invalid/runtime.zip","sha256":"{digest}",
               "size":{bytes},"unpack":"file","dest":"{library}"}}]}}}}}}"#
    )
}

fn a_depth_manifest() -> String {
    let digest = "0000000000000000000000000000000000000000000000000000000000000004";
    let bytes = ADDON_FILE_BYTES;
    format!(
        r#"{{"format":1,"id":"depth-anything-v2-small","kind":"model",
           "name":"Depth Anything V2 Small","version":"1.0","licence":"Apache-2.0",
           "platforms":{{"any":{{"downloads":[
             {{"url":"https://example.invalid/model.onnx","sha256":"{digest}",
               "size":{bytes},"unpack":"file","dest":"model.onnx"}}]}}}},
           "model":{{"task":"depth","arch":"depth-anything","file":"model.onnx",
                     "input":"pixel_values","output":"predicted_depth",
                     "size":518,"multiple":14}}}}"#
    )
}
