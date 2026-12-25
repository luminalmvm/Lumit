#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use lumit_core::mask::MaskMode;
use lumit_core::model::{LayerKind, ProjectItem};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::shape::ShapeItem;

use super::import;
use crate::import::Imported;

fn read(svg: &str) -> Imported {
    import(svg.as_bytes(), Path::new("art.svg")).expect("an SVG")
}

fn comp(imported: &Imported) -> &lumit_core::model::Composition {
    match imported.items.first() {
        Some(ProjectItem::Composition(c)) => c,
        _ => panic!("the comp comes first"),
    }
}

fn contents(layer: &lumit_core::model::Layer) -> &[ShapeEntry] {
    match &layer.kind {
        LayerKind::Shape { contents } => contents,
        _ => panic!("a Shape layer"),
    }
}

fn items(entries: &[ShapeEntry]) -> Vec<&ShapeItem> {
    let mut out = Vec::new();
    for entry in entries {
        match entry {
            ShapeEntry::Item(item) => out.push(item),
            ShapeEntry::Group(g) => out.extend(items(&g.entries)),
            ShapeEntry::Modifier(_) => {}
        }
    }
    out
}

#[test]
fn one_group_round_everything_is_looked_through() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <g id="all"><rect id="a" width="5" height="5"/><rect id="b" x="5" width="5" height="5"/></g>
        </svg>"##,
    );
    let names: Vec<&str> = comp(&imported)
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["b", "a"]);
}

#[test]
fn a_filled_and_outlined_path_is_one_item_with_transforms_worked_in() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g id="box" transform="translate(10 20)">
              <rect width="10" height="10" fill="red" stroke="black" stroke-width="2"/>
            </g>
        </svg>"##,
    );
    let layer = &comp(&imported).layers[0];
    let art = items(contents(layer));
    assert_eq!(art.len(), 1);
    let item = art[0];
    assert!(item.fill.is_some() && item.stroke.is_some());
    assert_eq!(item.stroke_width.value_at(0.0), 2.0);
    let xs: Vec<f64> = item.path.vertices.iter().map(|v| v.pos.0).collect();
    let ys: Vec<f64> = item.path.vertices.iter().map(|v| v.pos.1).collect();
    assert_eq!(xs.iter().copied().fold(f64::MAX, f64::min), 10.0);
    assert_eq!(ys.iter().copied().fold(f64::MIN, f64::max), 30.0);
    assert!(item.path.closed);
    assert_eq!(item.path.vertices.len(), 4, "{:?}", item.path.vertices);
}

#[test]
fn a_path_with_a_hole_is_a_combine_run() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <path id="ring" fill-rule="evenodd" d="M0 0H100V100H0Z M25 25H75V75H25Z"/>
        </svg>"##,
    );
    let layer = &comp(&imported).layers[0];
    let art = items(contents(layer));
    assert_eq!(art.len(), 2);
    assert_eq!(art[0].combine, 0);
    assert_eq!(art[1].combine, 4);
}

#[test]
fn a_linear_gradient_keeps_its_ends_and_stops() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="10">
            <linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="100" y2="0">
              <stop offset="0" stop-color="#000"/>
              <stop offset="0.5" stop-color="#f00"/>
              <stop offset="1" stop-color="#fff" stop-opacity="0.5"/>
            </linearGradient>
            <rect id="bar" width="100" height="10" fill="url(#g)"/>
        </svg>"##,
    );
    let layer = &comp(&imported).layers[0];
    let item = items(contents(layer))[0];
    assert_eq!(item.gradient, 1);
    assert_eq!(item.gradient_end_x.value_at(0.0), 100.0);
    assert_eq!(item.gradient_end_opacity.value_at(0.0), 50.0);
    assert_eq!(item.gradient_stops.len(), 1);
}

#[test]
fn a_clip_on_a_part_is_its_layers_mask() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <clipPath id="c"><circle cx="50" cy="50" r="40"/></clipPath>
            <g id="clipped" clip-path="url(#c)"><rect width="100" height="100"/></g>
            <rect id="other" width="10" height="10"/>
        </svg>"##,
    );
    let c = comp(&imported);
    let clipped = c
        .layers
        .iter()
        .find(|l| l.name == "clipped")
        .expect("the part");
    assert_eq!(clipped.masks.len(), 1);
}

#[test]
fn something_else_is_not_an_svg() {
    assert!(import(b"{\"v\":1}", Path::new("x.svg")).is_err());
}

#[test]
fn a_layer_for_each_path_when_asked() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g id="logo" opacity="0.5">
              <rect id="a" width="10" height="10" fill="red" stroke="blue"/>
              <g id="inner"><rect id="b" x="20" width="10" height="10"/><rect id="c" x="40" width="10" height="10"/></g>
            </g>
            <rect id="d" y="50" width="10" height="10"/>
        </svg>"##;
    let imported = super::import_as(
        svg.as_bytes(),
        Path::new("art.svg"),
        super::SvgLayers::Paths,
    )
    .expect("an SVG");
    let c = comp(&imported);
    let names: Vec<&str> = c.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["d", "c", "b", "a"]);
    let a = c.layers.iter().find(|l| l.name == "a").expect("a");
    assert_eq!(a.transform.opacity.value_at(0.0), 50.0);
    assert_eq!(items(contents(a)).len(), 1);
}

#[test]
fn pieces_apart_are_shapes_of_their_own_and_holes_stay() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <path id="waves" fill-rule="evenodd" d="M0 0H100V10H0Z M0 30H100V50H0Z M10 35H20V45H10Z M0 70H100V80H0Z"/>
        </svg>"##;
    let parts = read(svg);
    let layer = &comp(&parts).layers[0];
    match contents(layer) {
        [ShapeEntry::Group(g)] => {
            assert_eq!(g.name, "waves");
            assert_eq!(g.entries.len(), 3);
        }
        other => panic!("one group of three shapes: {other:?}"),
    }
    let paths = super::import_as(
        svg.as_bytes(),
        Path::new("art.svg"),
        super::SvgLayers::Paths,
    )
    .expect("an SVG");
    let names: Vec<&str> = comp(&paths)
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["waves 3", "waves 2", "waves 1"]);
    let middle = &comp(&paths).layers[1];
    let art = items(contents(middle));
    assert_eq!(art.len(), 2);
    assert_eq!(art[1].combine, 4);
}

#[test]
fn curved_pieces_whose_boxes_overlap_still_come_apart() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <g id="logo">
                <path d="M10 60C30 10 70 10 90 60L80 64C64 26 36 26 20 64Z M20 70C36 36 64 36 80 70L72 74C60 48 40 48 28 74Z M30 80C42 60 58 60 70 80L62 84C54 72 46 72 38 84Z"/>
            </g>
            <rect id="frame" width="5" height="5"/>
        </svg>"##;
    let paths = super::import_as(
        svg.as_bytes(),
        Path::new("art.svg"),
        super::SvgLayers::Paths,
    )
    .expect("an SVG");
    let names: Vec<&str> = comp(&paths)
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["frame", "logo 1 3", "logo 1 2", "logo 1 1"]);
}

#[test]
fn an_outline_keeps_its_line_cap_and_join() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <path d="M10 10 L90 10 L90 90" fill="red" stroke="black" stroke-width="4"
                  stroke-linecap="square" stroke-linejoin="bevel"/>
            <path d="M10 50 L90 50" fill="none" stroke="black" stroke-width="4"
                  stroke-linecap="round" stroke-linejoin="round"/>
        </svg>"##,
    );
    let ends: Vec<Option<(u32, u32)>> = comp(&imported)
        .layers
        .iter()
        .flat_map(|l| {
            items(contents(l))
                .into_iter()
                .map(|i| i.stroke_ends.as_deref().map(|e| (e.cap, e.join)))
        })
        .collect();
    assert!(ends.contains(&Some((2, 2))), "square and bevel: {ends:?}");
    assert!(ends.contains(&None), "round at both is no choice: {ends:?}");
}

#[test]
fn a_picture_is_cut_by_every_clip_path_round_it() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <clipPath id="two"><rect width="30" height="100"/><rect x="60" width="30" height="100"/></clipPath>
            <clipPath id="box"><rect x="20" y="30" width="10" height="10"/></clipPath>
            <g id="photo" clip-path="url(#box)"><g clip-path="url(#two)">
                <image x="10" y="20" width="40" height="40" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="/>
            </g></g>
            <rect id="other" width="10" height="10"/>
        </svg>"##,
    );
    let mut layers = comp(&imported).layers.iter();
    let picture = layers
        .find(|l| matches!(l.kind, LayerKind::Footage { .. }))
        .expect("the picture");
    let modes: Vec<MaskMode> = picture.masks.iter().map(|m| m.mode).collect();
    assert_eq!(modes, [MaskMode::Add, MaskMode::Add, MaskMode::Intersect]);
    let corner = |n: usize| picture.masks[2].path.vertices[n].pos;
    assert_eq!((corner(0), corner(2)), ((0.25, 0.25), (0.5, 0.5)));
}

#[test]
fn a_clips_separate_shapes_all_show_whichever_way_they_are_drawn() {
    use lumit_core::mask::MaskMode;
    let got = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <clipPath id="c"><rect width="40" height="40"/>
            <path d="M60 60 V100 H100 V60 Z M70 70 H90 V90 H70 Z"/></clipPath>
            <g id="clipped" clip-path="url(#c)"><rect width="100" height="100"/></g>
            <rect width="5" height="5"/></svg>"##,
    );
    let clipped = comp(&got).layers.iter().find(|l| l.name == "clipped");
    let modes: Vec<_> = clipped.unwrap().masks.iter().map(|m| m.mode).collect();
    assert_eq!(modes, [MaskMode::Add, MaskMode::Subtract, MaskMode::Add]);
    assert!(got.report.is_empty(), "{:?}", got.report);
}

#[test]
fn a_dash_is_measured_against_the_length_a_path_says_it_has() {
    let imported = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none" stroke="red">
        <path d="M10 10h40v40h-40z" pathLength="1" stroke-dasharray=".25 1" stroke-dashoffset="-.5"/>
        <path id="line" d="M0 0h50" pathLength="100" transform="scale(2)" stroke-dasharray="100"/>
        </svg>"#,
    );
    let layers = &comp(&imported).layers;
    let dashes = |n: usize| {
        let item = items(contents(&layers[n]))[0];
        let mut all: Vec<f64> = item
            .dashes
            .iter()
            .map(|d| d.value_at(0.0).round())
            .collect();
        all.push(item.dash_offset.value_at(0.0).round());
        (layers[n].name.clone(), all)
    };
    assert_eq!(dashes(1), ("Path 1".into(), vec![40.0, 160.0, -80.0]));
    assert_eq!(dashes(0).0, "line");
    assert_eq!(dashes(0).1.first(), Some(&100.0));
}

#[test]
fn what_an_svg_loses_is_in_the_report() {
    let said = |art: &str| {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <radialGradient id="r"><stop stop-color="red"/><stop offset="1"/></radialGradient>
            {art}</svg>"##
        );
        let rows = read(&svg).report;
        rows.iter()
            .map(|r| r.reason.to_string())
            .collect::<String>()
    };
    let missing = said(r#"<image href="not here.png" width="5" height="5"/>"#);
    assert!(missing.contains("Picture"), "{missing}");
    let line = r#"<path d="M0 0h5v5" stroke="red" transform="scale(3 1)"/>"#;
    assert!(said(line).contains("Stroke width"));
    let mirrored =
        r##"<rect width="5" height="5" y="-5" fill="url(#r)" transform="scale(1 -1)"/>"##;
    assert_eq!(said(mirrored), "");
}

#[test]
fn a_linked_picture_with_a_space_in_its_name_is_found() {
    let dir = std::env::temp_dir().join(format!("lumit-svg-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("my logo.gif"), b"GIF89a\x01\0\x01\0\0\0\0").unwrap();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <image href="my%20logo.gif" width="5" height="5"/></svg>"#;
    let got = import(svg.as_bytes(), &dir.join("art.svg")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((comp(&got).layers.len(), got.report.len()), (1, 0));
}

#[test]
fn a_loop_of_one_curve_is_drawn() {
    let got = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <path d="M5 9C-5 0 15 0 5 9Z"/></svg>"#,
    );
    let entries = contents(&comp(&got).layers[0]);
    let path = &items(entries)[0].path;
    assert_eq!((path.vertices.len(), path.closed), (2, true));
}
