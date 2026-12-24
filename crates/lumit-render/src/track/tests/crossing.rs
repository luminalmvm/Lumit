use super::*;

/// A textured card that slides right across a plain frame.
struct Card;

const CARD: Quad = [[30.0, 90.0], [130.0, 90.0], [30.0, 190.0], [130.0, 190.0]];
const FRAMES: usize = 36;
const STEP: f64 = 7.0;

impl LumaFrames for Card {
    fn info(&self) -> (usize, u32, u32, f64) {
        (FRAMES, W as u32, H as u32, FPS)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        let at = |i: usize| {
            let (x, y) = ((i % W) as f64 - STEP * n as f64, (i / W) as f64);
            let inside = (20.0..140.0).contains(&x) && (80.0..200.0).contains(&y);
            if inside {
                texture(x, y)
            } else {
                0.35
            }
        };
        (n < FRAMES).then(|| (0..W * H).map(at).collect())
    }
}

fn card_job(kind: JobKind, outlines: Vec<Vec<[f64; 2]>>, follow: u32) -> Job {
    let settings = AnalysisSettings {
        follow,
        ..AnalysisSettings::default()
    };
    let masks = MaskTrack::default().within_all(outlines);
    Job {
        media: Uuid::now_v7(),
        key: Some(AnalysisKey::new(&fingerprint("card"), settings, &masks)),
        settings,
        kind,
        masks,
        open: Box::new(|| Some(Box::new(Card) as Box<dyn LumaFrames>)),
        analyse: true,
        range: None,
    }
}

fn surface() -> Job {
    let kind = JobKind::Planar { quad: CARD };
    card_job(kind, vec![quad_outline(CARD)], 0)
}

#[test]
fn a_shape_is_followed_out_of_where_it_was_drawn() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let regions = PointRegions {
        points: [[70.0, 130.0], [95.0, 145.0]],
        two: true,
        radius: 30.0,
    };
    let points = card_job(JobKind::Points { regions }, regions.outlines(), 2);
    for job in [surface(), points] {
        let (out, _) = run_here_answer(job, &AtomicBool::new(false));
        let Answer::Planar(track) = out.expect("the card is followable").2 else {
            panic!("not a planar answer");
        };
        assert_eq!(track.frames.len(), FRAMES);
        for f in &track.frames {
            for (got, start) in f.corners.iter().zip(track.reference_quad) {
                let want = [start[0] + STEP * f.frame as f64, start[1]];
                let off = (got[0] - want[0]).hypot(got[1] - want[1]);
                assert!(off < 1.5, "frame {}: {got:?} against {want:?}", f.frame);
            }
        }
    }
    clear();
}

#[test]
fn a_track_that_was_lost_is_tracked_again_when_asked() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let job = surface();
    let (key, id) = (job.key.unwrap(), job.media);
    let (out, _) = run_here_answer(surface(), &AtomicBool::new(false));
    let (fps, frames, answer) = out.unwrap();
    let Answer::Planar(mut track) = answer else {
        panic!("not a planar answer");
    };
    track.frames.truncate(9);
    write_sidecar(dir.path(), key, fps, frames, &Answer::Planar(track));
    let last = |analyse| {
        let mut job = surface();
        (job.media, job.analyse) = (id, analyse);
        run(job, &AtomicBool::new(false));
        Store.planar_range(id).unwrap().last_frame
    };
    assert_eq!(last(false), 8, "what is on disk is shown as it is");
    assert_eq!(last(true), FRAMES as i64 - 1);
    clear();
}
