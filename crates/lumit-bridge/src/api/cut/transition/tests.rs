use super::*;

#[test]
fn the_clip_running_into_another_is_the_first_one_on_the_row() {
    let mut seed = 5_u64;
    let mut roll = |below: i64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        Rational::new((seed >> 33) as i64 % below, 10).expect("a time")
    };
    let source = ClipSource::Solid(Uuid::nil());
    let mut met = 0;
    for _ in 0..200 {
        let mut row = Vec::new();
        for _ in 0..12 {
            let (start, length) = (roll(60), roll(20));
            row.push(Clip::new(source, Rational::ZERO, length, start, length));
        }
        let into_each = incoming_overlaps(&row);
        for clip in &row {
            let into =
                |o: &&Clip| o.id != clip.id && follows(o, clip) && clip.place_start < o.place_end();
            let first = row.iter().find(into).map(|o| o.id);
            assert_eq!(into_each.get(&clip.id).copied(), first);
            met += usize::from(first.is_some());
        }
    }
    assert_ne!(met, 0);
}
