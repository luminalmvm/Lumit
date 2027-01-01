#![allow(clippy::unwrap_used)]

use super::frame::most_present;

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12)
}

#[test]
fn a_frame_gives_its_common_colours_and_a_small_accent_and_skips_what_is_transparent() {
    let mut rgba = Vec::new();
    for i in 0..100_000_u32 {
        let shade = (i % 40) as u8;
        rgba.extend(match i % 100 {
            0 => [230, 30, 40, 255],
            1..=30 => [200 + shade / 8, 200 + shade / 8, 200 + shade / 8, 255],
            31..=60 => [0, 255, 0, 0],
            _ => [20 + shade / 4, 40 + shade / 4, 120 + shade, 255],
        });
    }
    let three = most_present(&rgba, 3);
    assert_eq!(three.len(), 3);
    assert!(three[0][2] > 110 && three[0][0] < 40, "{three:?}");
    assert_eq!(three[1], [230, 30, 40]);
    assert!(near(three[2], [202, 202, 202]), "{three:?}");
    assert_eq!(most_present(&rgba, 3), three);
    assert!(most_present(&rgba, 8)
        .iter()
        .all(|c| !near(*c, [0, 255, 0])));

    let mut browns = Vec::new();
    for i in 0..100_000_u32 {
        let shade = (i % 61) as u8;
        browns.extend(match i % 1000 {
            0 | 1 => [60, 190, 70, 255],
            2..=8 => [240, 240, 240, 255],
            _ => [70 + shade, 45 + shade / 3 * 2, 27 + shade / 3, 255],
        });
    }
    let few = most_present(&browns, 3);
    assert_eq!(few[1..], [[60, 190, 70], [240, 240, 240]], "{few:?}");
    assert!(most_present(&browns, 16).len() < 8);

    let flat = [[255, 136, 0, 255]; 64].concat();
    assert_eq!(most_present(&flat, 5), vec![[255, 136, 0]]);
    assert!(most_present(&[10, 20, 30, 0], 5).is_empty());
}

#[test]
fn a_composition_gives_each_colour_its_shown_elements_use_once() {
    use crate::edits::{base_layer, new_comp_ops, CompSettings};
    use crate::mask::BezierPath;
    use crate::model::{Document, LayerKind, LinearColour};
    use crate::ops::{apply, Op};
    use crate::shape::ShapeItem;

    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let duration = doc.comp(comp).unwrap().duration.0;
    let red = LinearColour([1.0, 0.0, 0.0, 1.0]);
    let blue = LinearColour([0.0, 0.0, 1.0, 1.0]);
    let green = LinearColour([0.0, 1.0, 0.0, 1.0]);
    let path = BezierPath {
        vertices: Vec::new(),
        closed: true,
    };
    let shape = |fill| ShapeItem::filled("Shape", path.clone(), fill);
    let mut ramp = shape(red);
    ramp.gradient = 1;
    ramp.gradient_colour = Some(crate::shape::colour::still(blue));
    let mut unseen = shape(green);
    unseen.hidden = true;
    let layer = |items: Vec<ShapeItem>| {
        let contents = items
            .into_iter()
            .map(crate::shape::modifier::ShapeEntry::Item)
            .collect();
        base_layer(
            "Shapes".into(),
            LayerKind::Shape { contents },
            duration,
            Default::default(),
        )
    };
    let mut off = layer(vec![shape(green)]);
    off.switches.visible = false;
    for layer in [layer(vec![ramp, unseen, shape(red)]), off] {
        let add = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(&mut doc, &add).unwrap();
    }
    let bytes: Vec<_> = super::of_composition(&doc, comp, 0.0)
        .iter()
        .map(|colour| colour.map(|v| (v * 255.0).round() as u8))
        .collect();
    assert_eq!(bytes, vec![[255, 0, 0], [0, 0, 255]]);
}

#[test]
fn a_composition_gives_the_colours_of_two_hundred_nested_comps_and_no_more() {
    use crate::edits::{base_layer, new_comp_ops, CompSettings};
    use crate::model::{Document, LayerKind, LinearColour, ProjectItem, SolidDef};
    use crate::ops::apply;
    use uuid::Uuid;

    let mut doc = Document::new();
    let (first, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let blank = doc.comp(first).unwrap().clone();
    let layer = |kind| base_layer("Layer".into(), kind, blank.duration.0, Default::default());
    let mut next = None;
    for level in (1..=201).rev() {
        let mut comp = blank.clone();
        comp.id = Uuid::now_v7();
        if let Some(inner) = next.replace(comp.id) {
            comp.layers.push(layer(LayerKind::Precomp { comp: inner }));
        }
        if level >= 200 {
            let def = Uuid::now_v7();
            let green = f32::from(level == 201);
            doc.items.push(ProjectItem::Solid(SolidDef {
                id: def,
                name: "Solid".into(),
                colour: LinearColour([1.0 - green, green, 0.0, 1.0]),
                width: 8,
                height: 8,
                extra: serde_json::Map::new(),
            }));
            comp.layers.push(layer(LayerKind::Solid { def }));
        }
        doc.items.push(ProjectItem::Composition(comp.into()));
    }
    let found = super::of_composition(&doc, next.unwrap(), 0.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0][0] > found[0][1], "{found:?}");
}

#[test]
fn linked_colours_follow_their_palette_and_let_go_when_edited_by_hand() {
    use super::links::{self, ColourLink};
    use super::Palette;
    use crate::anim::lanes::{Blend, Lane, Stack};
    use crate::anim::{Animation, Property};
    use crate::edits::{base_layer, identity::renew_layer, new_comp_ops, CompSettings};
    use crate::mask::BezierPath;
    use crate::model::{Document, LayerKind, LinearColour, Swatch};
    use crate::ops::{apply, Op};
    use crate::shape::{colour, modifier, ShapeItem};
    use uuid::Uuid;

    let palette = |id, colours: [[f32; 3]; 2], ids: [Uuid; 2]| Palette {
        id,
        name: "Brand".into(),
        colours: (colours.into_iter().zip(ids))
            .map(|([r, g, b], id)| Swatch {
                colour: LinearColour([r, g, b, 1.0]),
                name: None,
                id: Some(id),
            })
            .collect(),
        board: Vec::new(),
        extra: serde_json::Map::new(),
    };
    let ids = [Uuid::now_v7(), Uuid::now_v7()];
    let brand = Uuid::now_v7();
    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    doc.palettes = vec![palette(brand, [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], ids)];

    let path = BezierPath {
        vertices: Vec::new(),
        closed: true,
    };
    let item = ShapeItem::filled("Shape", path, LinearColour([0.2, 0.2, 0.2, 0.5]));
    let owner = item.id;
    let layer = base_layer(
        "Shapes".into(),
        LayerKind::Shape {
            contents: vec![modifier::ShapeEntry::Item(item)],
        },
        doc.comp(comp).unwrap().duration.0,
        Default::default(),
    );
    let link = ColourLink {
        owner,
        slot: "fill".into(),
        palette: brand,
        colour: ids[0],
        shown: [0.0; 3],
    };
    let red = links::tie(&doc, &layer, vec![link.clone()]).unwrap().layer;
    let mut shaded = layer.clone();
    if let LayerKind::Shape { contents } = &mut shaded.kind {
        modifier::items_mut(contents, &mut |item| {
            for channel in item.fill.iter_mut().flatten().take(3) {
                channel.animation = Animation::Layered(Box::new(Stack {
                    base: channel.animation.clone(),
                    lanes: vec![Lane {
                        id: brand,
                        name: String::new(),
                        enabled: true,
                        linked: false,
                        blend: Blend::Multiply,
                        value: Property::fixed(0.0),
                        weight: Property::fixed(50.0),
                    }],
                }));
            }
        });
    }
    let shadow = links::tie(&doc, &shaded, vec![link]).unwrap().layer;
    let mut copy = shadow.clone();
    renew_layer(&mut copy);
    let mut edited = red.clone();
    renew_layer(&mut edited);
    if let LayerKind::Shape { contents } = &mut edited.kind {
        modifier::items_mut(contents, &mut |item| {
            item.fill = Some(colour::still(LinearColour([0.7, 0.7, 0.7, 1.0])));
        });
    }
    assert!(links::live(&doc, &edited).is_empty());
    let mut other = shadow;
    other.id = Uuid::now_v7();
    doc.comp_mut(comp).unwrap().layers = vec![red, other, copy, edited];

    let fills = |doc: &Document| {
        (doc.comp(comp).unwrap().layers.iter())
            .map(|layer| {
                let LayerKind::Shape { contents } = &layer.kind else {
                    unreachable!()
                };
                colour::at(modifier::items(contents)[0].fill.as_ref().unwrap(), 0.0).0
            })
            .collect::<Vec<_>>()
    };
    let before = fills(&doc);
    assert_eq!(before[0], [1.0, 0.0, 0.0, 0.5]);
    assert!((before[1][0] - 0.5).abs() < 0.001, "{before:?}");
    assert_eq!(before[1], before[2]);

    let green = vec![palette(brand, [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], ids)];
    let mut ops = links::followed(&doc, &green);
    ops.insert(0, Op::SetProjectPalettes { palettes: green });
    let undo = apply(&mut doc, &Op::Batch { ops }).unwrap();
    let after = fills(&doc);
    assert_eq!(after[0], [0.0, 1.0, 0.0, 0.5]);
    assert_eq!(after[1], after[2]);
    assert!(after[1][1] == 0.5 && after[1][0] == 0.0);
    assert_eq!(after[3], before[3]);

    let sea = Uuid::now_v7();
    let more = [Uuid::now_v7(), Uuid::now_v7()];
    let mut swapped = doc.clone();
    swapped
        .palettes
        .push(palette(sea, [[0.0, 0.0, 1.0], [1.0; 3]], more));
    let ops = links::pointed_at(&swapped, sea);
    apply(&mut swapped, &Op::Batch { ops }).unwrap();
    assert_eq!(fills(&swapped)[0], [0.0, 0.0, 1.0, 0.5]);

    apply(&mut doc, &undo).unwrap();
    assert_eq!(fills(&doc), before);
    assert_eq!(
        links::live(&doc, &doc.comp(comp).unwrap().layers[0]).len(),
        1
    );
}

#[test]
fn a_linked_solid_and_light_follow_and_leave_an_unlinked_layer_alone() {
    use super::links::{self, ColourLink};
    use super::Palette;
    use crate::edits::{base_layer, new_comp_ops, CompSettings};
    use crate::model::{
        Document, Layer, LayerKind, LightDef, LinearColour, ProjectItem, SolidDef, Swatch,
    };
    use crate::ops::{apply, Op};
    use uuid::Uuid;

    let (brand, swatch) = (Uuid::now_v7(), Uuid::now_v7());
    let palette = |[r, g, b]: [f32; 3]| Palette {
        id: brand,
        name: "Brand".into(),
        colours: vec![Swatch {
            colour: LinearColour([r, g, b, 1.0]),
            name: None,
            id: Some(swatch),
        }],
        board: Vec::new(),
        extra: serde_json::Map::new(),
    };
    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    doc.palettes = vec![palette([1.0, 0.0, 0.0])];
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "White".into(),
        colour: LinearColour([1.0; 4]),
        width: 100,
        height: 100,
        extra: serde_json::Map::new(),
    }));
    let span = doc.comp(comp).unwrap().duration.0;
    let made = |kind| base_layer("Layer".into(), kind, span, Default::default());
    doc.comp_mut(comp).unwrap().layers = vec![
        made(LayerKind::Solid { def }),
        made(LayerKind::Solid { def }),
        made(LayerKind::Solid { def }),
        made(LayerKind::Light {
            light: Box::new(LightDef::default()),
        }),
    ];
    let link = |doc: &mut Document, at: usize, slot: &str| {
        let layer = doc.comp(comp).unwrap().layers[at].clone();
        let wanted = ColourLink {
            owner: layer.id,
            slot: slot.into(),
            palette: brand,
            colour: swatch,
            shown: [0.0; 3],
        };
        let after = links::tie(doc, &layer, vec![wanted]).unwrap();
        let ops = links::ops_between(doc, comp, &layer, &after);
        apply(doc, &Op::Batch { ops }).unwrap();
    };
    let shown = |doc: &Document| {
        let of = |layer: &Layer| match &layer.kind {
            LayerKind::Light { light } => [0, 1, 2].map(|i| light.colour[i].value_at(0.0) as f32),
            _ => {
                let LinearColour([r, g, b, _]) = layer.own_colour(doc).unwrap();
                [r, g, b]
            }
        };
        let layers = &doc.comp(comp).unwrap().layers;
        layers.iter().map(of).collect::<Vec<_>>()
    };
    let (red, green, white) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0; 3]);
    link(&mut doc, 0, "fill");
    link(&mut doc, 3, "light");
    assert_eq!(shown(&doc), [red, white, white, red]);

    let first = doc.comp(comp).unwrap().layers[0].clone();
    let mut copy = first.clone();
    crate::edits::identity::renew_layer(&mut copy);
    doc.comp_mut(comp).unwrap().layers.push(copy);
    let items = doc.items.len();
    let turn = |doc: &mut Document, to: [f32; 3]| {
        let palettes = vec![palette(to)];
        let mut ops = links::followed(doc, &palettes);
        ops.insert(0, Op::SetProjectPalettes { palettes });
        apply(doc, &Op::Batch { ops }).unwrap()
    };
    let undo = turn(&mut doc, green);
    assert_eq!(shown(&doc), [green, white, white, green, green]);
    assert_eq!(doc.items.len(), items);
    apply(&mut doc, &undo).unwrap();
    assert_eq!(shown(&doc), [red, white, white, red, red]);

    let layers = &mut doc.comp_mut(comp).unwrap().layers;
    layers[4].extra.clear();
    turn(&mut doc, green);
    assert_eq!(shown(&doc), [green, white, white, green, red]);

    let layers = &mut doc.comp_mut(comp).unwrap().layers;
    for at in [0, 1] {
        layers[at] = crate::sequence::placement::as_sequence(&layers[at])
            .unwrap()
            .unwrap();
    }
    link(&mut doc, 1, "fill");
    assert_eq!(shown(&doc), [green, green, white, green, red]);
    turn(&mut doc, [1.0, 0.0, 0.0]);
    assert_eq!(shown(&doc), [red, red, white, red, red]);
    let cut = doc.comp(comp).unwrap().layers[1].clone();
    assert!(matches!(&cut.kind, LayerKind::Sequence { .. }));
    assert_eq!(links::live(&doc, &cut).len(), 1);
    doc.palettes.clear();
    assert!(links::live(&doc, &cut).is_empty());
}
