#![allow(clippy::unwrap_used, clippy::panic)]

use lumit_colour::config::Config;
use lumit_colour::op::Direction;
use lumit_colour::resolve::LoadedConfig;

const CC: &str = r#"<ColorCorrection id="a">
  <SOPNode><Slope>1.2 1 0.9</Slope><Offset>0 0 0</Offset><Power>1.1 1.1 1.1</Power></SOPNode>
  <SatNode><Saturation>1.4</Saturation></SatNode>
</ColorCorrection>"#;

#[test]
fn ranges_and_grades_give_what_opencolorio_gives() {
    let grade = "slope: [1.2, 1, 0.9], power: [1.1, 1.1, 1.1]";
    let open = [
        [3.317_721, 0.303_395, -0.664_737],
        [23.404_888, 3.514_991, -2.705_498],
    ];
    let held = [[1.0, 0.434_627, 0.0], [1.0, 1.0, 0.0]];
    let rows = [
        (
            "!<RangeTransform> {min_in_value: 0, min_out_value: 0}".to_owned(),
            [[2.0, 0.5, 0.0], [12.0, 4.0, 0.2]],
        ),
        (
            "!<RangeTransform> {max_in_value: 10, max_out_value: 10}".to_owned(),
            [[2.0, 0.5, -0.25], [10.0, 4.0, 0.2]],
        ),
        (
            "!<RangeTransform> {min_in_value: 0, max_in_value: 4, min_out_value: 0, max_out_value: 1, style: noClamp}".to_owned(),
            [[0.5, 0.125, -0.0625], [3.0, 1.0, 0.05]],
        ),
        (format!("!<CDLTransform> {{{grade}, sat: 1.4}}"), open),
        (format!("!<CDLTransform> {{{grade}, saturation: 1.4}}"), open),
        (format!("!<CDLTransform> {{{grade}, sat: 1.4, style: asc}}"), held),
        ("!<FileTransform> {src: a.cc}".to_owned(), open),
        ("!<FileTransform> {src: a.cc, cdl_style: asc}".to_owned(), held),
    ];
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::write(dir.join("a.cc"), CC).unwrap();
    for (transform, want) in rows {
        let text = format!(
            "ocio_profile_version: 2\nroles: {{scene_linear: lin}}\ncolorspaces:\n  - !<ColorSpace> {{name: lin}}\n  - !<ColorSpace>\n    name: out\n    from_scene_reference: {transform}\n"
        );
        let config = LoadedConfig::new(Config::parse(dir, &text).unwrap());
        let chain = config.space_to_space("lin", "out").unwrap();
        for (input, want) in [[2.0, 0.5, -0.25], [12.0, 4.0, 0.2]].into_iter().zip(want) {
            let got = chain.eval(input);
            let near = got
                .iter()
                .zip(want)
                .all(|(g, w): (_, f32)| (g - w).abs() < 1e-4 * w.abs().max(1.0));
            assert!(near, "{transform}: {input:?} gave {got:?}, not {want:?}");
        }
    }
}

#[test]
fn black_in_acescc_is_where_the_academy_puts_it() {
    let style = "ACEScc_to_ACES2065-1";
    let [to_log, from_log] = [Direction::Inverse, Direction::Forward]
        .map(|dir| lumit_colour::builtin::resolve(style, dir).unwrap());
    let black = to_log.eval([0.0; 3]);
    for code in black {
        assert!((code + 0.358_448).abs() < 1e-5, "{code}");
    }
    assert!(from_log.eval(black).iter().all(|v| v.abs() < 1e-6));
}
