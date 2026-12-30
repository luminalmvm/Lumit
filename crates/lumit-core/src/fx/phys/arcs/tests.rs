use super::light::{frame, Job, Shot};
use super::timing::timing;
use super::{bolt_seed, channel, strike, ArcMode, ArcSettings, Ends, Segment};

fn settings(mode: ArcMode) -> ArcSettings {
    ArcSettings {
        mode,
        detail: 16,
        spread: 0.2,
        ..ArcSettings::default()
    }
}

fn bits(segs: &[Segment]) -> Vec<[u32; 9]> {
    segs.iter()
        .map(|g| {
            let [a, b, c] = g.p0.map(f32::to_bits);
            let [d, e, f] = g.p1.map(f32::to_bits);
            [
                a,
                b,
                c,
                d,
                e,
                f,
                g.bright.to_bits(),
                g.width.to_bits(),
                g.lead.to_bits(),
            ]
        })
        .collect()
}

fn job_bits(jobs: &[Job]) -> Vec<[u32; 4]> {
    jobs.iter()
        .map(|j| {
            [
                j.p0[0].to_bits(),
                j.p1[2].to_bits(),
                j.rgb[1].to_bits(),
                j.intensity.to_bits(),
            ]
        })
        .collect()
}

fn fresh(s: &ArcSettings, seed: u32, flash: i32) -> Option<std::sync::Arc<Vec<Segment>>> {
    strike::bolt(s, seed, flash, &|| false).map(std::sync::Arc::new)
}

fn build(mode: ArcMode, seed: u32, t: f64) -> (Vec<[u32; 9]>, Vec<[u32; 4]>) {
    let s = settings(mode);
    let sb = bolt_seed(seed, 0);
    let tm = timing(&s, sb, t, t);
    let mut out = Vec::new();
    channel(
        &s,
        sb,
        &tm,
        t,
        [0.0, 0.0, 0.0],
        [0.3, 1.0, 0.1],
        &fresh,
        &mut out,
    );
    let shot = Shot {
        ends: Ends {
            open: [[0.0, 0.0, 0.0], [0.3, 1.0, 0.1]],
            close: [[0.0, 0.0, 0.0], [0.3, 1.0, 0.1]],
            times: [t, t + 0.02],
        },
        shutter: [t, t + 0.02],
        frame: [t, t + 0.04],
        exposure: 1.0,
        focal_px: 1000.0,
        project: None,
        bolts: &fresh,
    };
    (
        bits(&out),
        job_bits(&frame(&s, seed, &shot).unwrap_or_default()),
    )
}

#[test]
fn a_channel_is_the_same_for_the_same_seed_and_time() {
    for mode in [ArcMode::Steady, ArcMode::Crackle, ArcMode::Strike] {
        let (a, ja) = build(mode, 7, 0.8);
        let (b, jb) = build(mode, 7, 0.8);
        assert!(!a.is_empty(), "{mode:?} drew nothing");
        assert!(!ja.is_empty(), "{mode:?} lit nothing");
        assert_eq!(a, b, "{mode:?} channel changed between runs");
        assert_eq!(ja, jb, "{mode:?} light changed between runs");
        let (c, _) = build(mode, 8, 0.8);
        assert_ne!(a, c, "{mode:?} ignored the seed");
    }
}

#[test]
fn an_endless_branch_still_ends() {
    let s = ArcSettings {
        fork_length: 1e30,
        ..settings(ArcMode::Strike)
    };
    let sb = bolt_seed(3, 0);
    let tm = timing(&s, sb, 0.8, 0.8);
    let mut out = Vec::new();
    let (a, b) = ([0.0, 0.0, 0.0], [0.3, 1.0, 0.1]);
    channel(&s, sb, &tm, 0.8, a, b, &strike::fresh, &mut out);
    assert!(!out.is_empty() && out.len() <= super::MAX_SEGMENTS);
}
