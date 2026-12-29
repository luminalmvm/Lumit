//! The refusal taxonomy (docs/impl/ocio.md §7.6).
//!
//! In plain terms: `refusals/` is a folder of configs that each ask for exactly
//! one thing Lumit does not do. This test walks them and insists that every one
//! **refuses, and refuses by the right name** — the transform, the style, the
//! space, the file. Silence is the failure mode this whole design exists to
//! avoid: a config that half-works produces a picture that looks plausible and
//! is wrong, which nobody catches until a delivery is rejected.
//!
//! Adding a case is adding a file. The first line says what the refusal must
//! say: `# refuses: <text the message must contain>`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use lumit_colour::resolve::{all_views, unresolvable};
use lumit_colour::{config::Config, error::ColourError, resolve::LoadedConfig};

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/refusals")
}

fn sentence(e: &ColourError) -> String {
    let (debug, text) = (format!("{e:?}"), e.to_string());
    let mut id = String::new();
    for c in debug.chars().take_while(|c| c.is_alphanumeric()) {
        if c.is_uppercase() && !id.is_empty() {
            id.push('_');
        }
        id.push(c.to_ascii_lowercase());
    }
    assert_eq!(e.key(), id);
    for (name, value) in e.args() {
        assert!(debug.contains(&format!("{name}: ")), "{id} has no {name}");
        assert!(text.contains(&value), "{id} does not say its {name}");
    }
    text
}

fn refusals(dir: &Path, text: &str) -> Vec<String> {
    let config = match Config::parse(dir, text) {
        Ok(config) => config,
        Err(e) => return vec![sentence(&e)],
    };
    let loaded = LoadedConfig::new(config);
    let mut out: Vec<String> = unresolvable(&loaded)
        .into_iter()
        .map(|(name, e)| format!("{name}: {}", sentence(&e)))
        .collect();
    // A space may resolve one way and refuse the other, and a view is its own
    // walk, so both directions and every view are asked.
    for name in loaded.config.space_order.clone() {
        if let Err(e) = loaded.from_reference(&name) {
            out.push(format!("{name}: {}", sentence(&e)));
        }
    }
    for (display, view) in all_views(&loaded.config) {
        if let Err(e) = loaded.display_view(display, &view.name) {
            out.push(format!("{display}/{}: {}", view.name, sentence(&e)));
        }
    }
    out
}

#[test]
fn every_unsupported_config_refuses_by_name() {
    let dir = corpus();
    let entries = std::fs::read_dir(&dir).expect("the refusal corpus is readable");
    let mut checked = 0;
    for entry in entries {
        let path = entry.expect("a readable entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("ocio") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable config");
        let expected = text
            .lines()
            .next()
            .and_then(|l| l.trim().strip_prefix("# refuses:"))
            .map(str::trim)
            .unwrap_or_else(|| panic!("{path:?} has no '# refuses:' first line"))
            .to_string();

        let found = refusals(&dir, &text);
        assert!(
            !found.is_empty(),
            "{path:?} was accepted; it must refuse with {expected:?}"
        );
        assert!(
            found.iter().any(|m| m.contains(&expected)),
            "{path:?} refused, but not by name.\n  expected to contain: {expected}\n  got: {found:#?}"
        );
        checked += 1;
    }
    // A corpus that quietly emptied itself would pass every assertion above.
    assert!(checked >= 13, "only {checked} refusal cases were walked");
}

/// The other half of the promise: a config using only what Lumit implements
/// must resolve cleanly. Without this, "refuse everything" would pass the test
/// above.
#[test]
fn a_config_inside_the_implemented_set_does_not_refuse() {
    let text = r#"
ocio_profile_version: 2
search_path: luts
environment: {CUBE: tiny}
roles:
  scene_linear: lin
  aces_interchange: ACES2065-1
displays:
  sRGB:
    - !<View> {name: Standard, colorspace: out_srgb}
colorspaces:
  - !<ColorSpace>
    name: ACES2065-1
  - !<ColorSpace>
    name: lin
    to_scene_reference: !<BuiltinTransform> {style: ACEScg_to_ACES2065-1}
  - !<ColorSpace>
    name: cct
    to_scene_reference: !<BuiltinTransform> {style: ACEScct_to_ACES2065-1}
  - !<ColorSpace>
    name: out_srgb
    from_scene_reference: !<ExponentWithLinearTransform> {gamma: [2.4, 2.4, 2.4, 1], offset: [0.055, 0.055, 0.055, 0], direction: inverse}
  - !<ColorSpace>
    name: per_shot
    to_scene_reference: !<FileTransform> {src: $CUBE.spi3d}
    from_scene_reference: !<FileTransform> {src: "${CUBE}.spi3d"}
  # Declared in both directions, because a 3D table cannot be inverted and a
  # space that states only one side would rightly refuse the other (§4.3).
  - !<ColorSpace>
    name: cubed
    to_scene_reference: !<FileTransform> {src: tiny.spi3d}
    from_scene_reference: !<FileTransform> {src: tiny.spi3d}
  # The allocation transform Blender's configs build their log spaces from,
  # both spellings, one of them backwards.
  - !<ColorSpace>
    name: allocated
    from_scene_reference: !<GroupTransform>
      children:
        - !<AllocationTransform> {allocation: lg2, vars: [-12.47393, 12.5260688117]}
        - !<AllocationTransform> {allocation: uniform, vars: [0, 0.66], direction: inverse}
  # The two grading transforms Blender's AgX looks are built from, in the block
  # style and with the one-space indent the real configs write them in.
  - !<ColorSpace>
    name: graded
    from_scene_reference: !<GroupTransform>
      children:
        - !<GradingPrimaryTransform>
          style: log
          contrast: {rgb: [1.4, 1.4, 1.4], master: 1}
          saturation: 0.95
          pivot: {contrast: -0.2}
        - !<GradingToneTransform>
         shadows: {rgb: [0.2, 0.2, 0.2], master: 0.35, start: 0.4, pivot: 0.1}
"#;
    let found = refusals(&corpus(), text);
    assert!(found.is_empty(), "a supported config refused: {found:#?}");
}
