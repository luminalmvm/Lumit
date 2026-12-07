#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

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
fn each_top_level_part_is_a_layer_named_after_its_label() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg"
                xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"
                width="200" height="100">
            <g id="layer1" inkscape:label="Sky"><rect width="200" height="50" fill="blue"/></g>
            <g id="Layer_2" data-name="Ground"><rect y="50" width="200" height="50" fill="green"/></g>
        </svg>"##,
    );
    let c = comp(&imported);
    assert_eq!((c.width, c.height), (200, 100));
    let names: Vec<&str> = c.layers.iter().map(|l| l.name.as_str()).collect();
    // The comp lists its top layer first; the file draws its last part on top.
    assert_eq!(names, ["Ground", "Sky"]);
    assert_eq!(imported.layers, 2);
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
              <rect width="10" height="10" fill="#ff0000" stroke="#000000" stroke-width="2"/>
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
fn text_is_named_in_the_report() {
    let imported = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <text id="title" x="10" y="50">Hello</text>
            <rect id="r" width="10" height="10"/>
        </svg>"##,
    );
    assert!(imported
        .report
        .iter()
        .any(|row| row.path.to_string().contains("title")));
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
    // Three bars apart, the middle one with a hole.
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
    // Three nested arcs, as a logo's sound waves: each one's box holds the
    // next, but no arc is inside another's outline.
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
