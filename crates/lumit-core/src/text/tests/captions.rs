use super::*;

#[test]
fn spoken_selectors_follow_the_words_as_they_are_said() {
    let spoken = [
        SpokenWord {
            chars: 0..2,
            start: 1.0,
            end: 2.0,
            emphasis: false,
        },
        SpokenWord {
            chars: 3..5,
            start: 2.0,
            end: 3.0,
            emphasis: true,
        },
    ];
    let pushes = |mode: SelectorMode,
                  basis: SelectorBasis,
                  shape: SelectorShape,
                  ease: f64,
                  lt: f64|
     -> Vec<f32> {
        let mut a = TextAnimator::new("Said");
        a.selector.mode = mode;
        a.selector.basis = basis;
        a.selector.shape = shape;
        a.selector.ease = ease;
        a.position_y = Property::fixed(-10.0);
        glyph_xforms(&[a], "ab cd", lt, &spoken)
            .iter()
            .map(|x| -x.position[1] / 10.0)
            .collect()
    };
    let close = |got: Vec<f32>, want: [f32; 5]| {
        let same =
            got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4);
        assert!(same, "{got:?}, not {want:?}");
    };
    let words = SelectorBasis::Words;
    let step = SelectorShape::Square;
    close(
        pushes(SelectorMode::Current, words, step, 0.0, 1.5),
        [1.0, 1.0, 1.0, 0.0, 0.0],
    );
    close(pushes(SelectorMode::Said, words, step, 0.0, 2.5), [1.0; 5]);
    close(
        pushes(SelectorMode::Unsaid, words, step, 0.0, 1.5),
        [0.0, 0.0, 0.0, 1.0, 1.0],
    );
    close(
        pushes(SelectorMode::Emphasis, words, step, 0.0, 0.0),
        [0.0, 0.0, 0.0, 1.0, 1.0],
    );
    let letters = SelectorBasis::Characters;
    close(
        pushes(SelectorMode::Said, letters, step, 0.0, 1.4),
        [1.0, 0.0, 1.0, 0.0, 0.0],
    );
    let eased = pushes(
        SelectorMode::Current,
        words,
        SelectorShape::Smooth,
        0.5,
        2.25,
    );
    for w in eased {
        assert!((w - 0.5).abs() < 1e-4, "{w}");
    }
    assert!(pushes(SelectorMode::Said, words, SelectorShape::Bounce, 1.0, 1.5)[0] > 1.0);
    assert!(pushes(SelectorMode::Said, words, SelectorShape::Ramp, 1.0, 1.5)[0] > 0.4);

    let mut a = TextAnimator::new("Said");
    a.selector.mode = SelectorMode::Said;
    a.position_y = Property::fixed(-10.0);
    for x in glyph_xforms(&[a], "ab cd", 2.5, &[]) {
        assert_eq!(x.position[1], 0.0, "no words reach no letter");
    }
}

#[test]
fn caption_edges_share_duration_but_keep_their_own_order_and_pivots() {
    use crate::text::selector::{CaptionSpan, StaggerOrder};
    let mut a = TextAnimator::new("Pop");
    a.scale_x = Property::fixed(200.);
    a.selector.mode = SelectorMode::CaptionIn;
    a.selector.shape = SelectorShape::Ramp;
    a.selector.caption_frames = Some(12);
    let near = Near {
        caption: Some(CaptionSpan {
            start: 2.,
            end: 4.,
            fps: 24.,
        }),
        middles: (0_u8..5).map(|i| Some([f32::from(i) * 10., 0.])).collect(),
        ..Near::default()
    };
    let at = |a: &TextAnimator, frame: f64| {
        glyph_xforms_near(
            std::slice::from_ref(a),
            "ab cd",
            2. + frame / 24.,
            &[],
            &near,
        )
    };
    assert_eq!(at(&a, 0.)[0].position[0], -20.);
    let mut long = a.clone();
    long.selector.caption_frames = Some(96);
    for stagger in [None, Some(0), Some(50)] {
        long.selector.caption_stagger = stagger;
        long.selector.mode = SelectorMode::CaptionIn;
        let entered = at(&long, 24.);
        long.selector.mode = SelectorMode::CaptionOut;
        let leaving = at(&long, 24.);
        assert!(entered[0].scale[0] > 1.5);
        assert!(leaving[4].scale[0] > 1.5);
    }
    a.selector.basis = SelectorBasis::Words;
    a.selector.caption_stagger = Some(100);
    let mid = at(&a, 6.);
    assert_eq!(mid[0].scale[0], 1.);
    assert_eq!(mid[3].position[0], -5.);
    assert_eq!(mid[4].position[0], 5.);
    let mut exit = a.selector.clone();
    exit.mode = SelectorMode::CaptionOut;
    exit.order = StaggerOrder::Backward;
    exit.basis = SelectorBasis::CharactersExcludingSpaces;
    a.selectors.push(exit);
    let end = at(&a, 39.);
    assert_eq!(end[4].scale[0], 2.);
    assert_eq!(end[4].position[0], 0.);
    assert_eq!(end[3].scale[0], 1.);
    a.selector.basis = SelectorBasis::Characters;
    for order in [StaggerOrder::FromCentre, StaggerOrder::FromEdges] {
        a.selector.order = order;
        let x = at(&a, 4.);
        assert_eq!(x[0].scale, x[4].scale);
        assert_eq!(
            x[2].scale[0] < x[0].scale[0],
            order == StaggerOrder::FromCentre
        );
    }
}
