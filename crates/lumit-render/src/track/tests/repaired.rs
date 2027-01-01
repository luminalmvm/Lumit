use super::*;
use crate::track::repair::{removing, stand_in};
use lumit_core::fx::effects::camera_track::repaired;

fn none_of(solve: &CameraSolve, tracks: &[u32]) -> bool {
    solve.points.iter().all(|p| !tracks.contains(&p.track))
}

#[test]
fn deleted_points_solve_again_from_what_was_kept_and_undo_finds_the_first_solve() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let cancel = AtomicBool::new(false);
    let asked = || job(media, "repair", MaskTrack::default());
    run(asked(), &cancel);
    let whole = solved(media, 0).expect("the shot solves");

    let tracks: Vec<u32> = whole
        .solve
        .points
        .iter()
        .step_by(9)
        .map(|p| p.track)
        .collect();
    let gone = removing(media, 0, &tracks);
    assert_eq!(gone.len(), tracks.len());
    let to = repaired(media, &gone);
    stand_in(media, to, &gone);
    let meanwhile = solved(to, 0).expect("something to draw at once");
    assert_eq!(meanwhile.solve.poses, whole.solve.poses);
    assert!(none_of(&meanwhile.solve, &tracks));

    let mut again = asked().repaired(gone.clone());
    assert_eq!(again.media, to);
    again.open = Box::new(|| panic!("the clip was decoded again"));
    run(again, &cancel);
    let after = solved(to, 0).expect("the rest solves");
    assert_ne!(after.solve, meanwhile.solve);
    assert!(none_of(&after.solve, &tracks));
    let moved = |n: usize| {
        let (a, b) = (after.solve.poses[n].position, whole.solve.poses[n].position);
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt()
    };
    assert!((0..FRAMES).all(|n| moved(n) < 0.15), "the scene moved");
    assert_eq!(solved(media, 0).unwrap().solve, whole.solve);

    clear();
    let read = |mut job: Job| {
        job.analyse = false;
        let id = job.media;
        run(job, &cancel);
        solved(id, 0).expect("the file reads").solve.clone()
    };
    assert_eq!(read(asked()), whole.solve);
    assert_eq!(read(asked().repaired(gone)), after.solve);
    clear();
}

#[test]
fn a_solve_from_before_tracks_were_kept_still_loses_its_points() {
    let _serial = serially();
    let dir = tempfile::tempdir().unwrap();
    with_cache(dir.path());
    let media = Uuid::now_v7();
    let cancel = AtomicBool::new(false);
    let asked = || job(media, "older", MaskTrack::default());
    run(asked(), &cancel);
    let key = asked().key.unwrap();
    std::fs::remove_file(dir.path().join(key.tracks().file_name())).unwrap();
    let whole = solved(media, 0).unwrap();
    let tracks = [whole.solve.points[3].track];
    let gone = removing(media, 0, &tracks);
    clear();

    let mut warm = asked().repaired(gone.clone());
    let to = warm.media;
    warm.analyse = false;
    run(warm, &cancel);
    let shown = solved(to, 0).expect("the old file stands in");
    assert_eq!(shown.solve.poses, whole.solve.poses);
    assert!(none_of(&shown.solve, &tracks));

    run(asked().repaired(gone), &cancel);
    let after = solved(to, 0).expect("the shot is followed again");
    assert!(none_of(&after.solve, &tracks));
    clear();
}
