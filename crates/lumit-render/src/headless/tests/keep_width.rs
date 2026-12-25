use super::*;
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::shape::{colour, ShapeItem};

fn art(w: f64, h: f64, keep: bool) -> LayerKind {
    let corner = |x, y| lumit_core::mask::Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let path = lumit_core::mask::BezierPath {
        vertices: vec![corner(0.0, 0.0), corner(w, 0.0), corner(w, h)],
        closed: false,
    };
    let white = LinearColour([1.0; 4]);
    let mut item = ShapeItem::filled("Line", path, white);
    item.fill = None;
    item.stroke = Some(colour::still(white));
    item.stroke_width = Property::fixed(12.0);
    item.dashes = vec![Property::fixed(40.0), Property::fixed(30.0)];
    item.keep_width = keep;
    LayerKind::Shape {
        contents: vec![ShapeEntry::Item(item)],
    }
}

#[test]
fn an_outline_that_keeps_its_width_draws_as_the_stretched_path_would_unscaled() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let comp = push_comp(&mut doc, "Lines", 320, 240);
    let mut draw = |layers: Vec<lumit_core::model::Layer>| {
        doc.comp_mut(comp).unwrap().layers = layers;
        r.render_rgba(&Arc::new(doc.clone()), comp, 0, 1.0)
            .unwrap()
            .0
    };
    let layer = |kind, position: [f64; 2], scale: [f64; 2]| {
        let mut l = matrix_layer("Line", kind, 320, 240);
        l.transform.anchor_x = Property::zero();
        l.transform.anchor_y = Property::zero();
        l.transform.position_x = Property::fixed(position[0]);
        l.transform.position_y = Property::fixed(position[1]);
        l.transform.scale_x = Property::fixed(scale[0]);
        l.transform.scale_y = Property::fixed(scale[1]);
        l
    };
    let half = 6.0;
    let plain = draw(vec![layer(
        art(240.0, 120.0, false),
        [40.0 - half, 60.0 - half],
        [100.0; 2],
    )]);
    let lit = plain.chunks(4).filter(|p| p[0] > 128).count();
    assert!(lit > 1500, "{lit}");
    for [sx, sy] in [[3.0, 0.5], [0.25, 2.0]] {
        for by_parent in [false, true] {
            let kind = art(240.0 / sx, 120.0 / sy, true);
            let at = [40.0 - half * sx, 60.0 - half * sy];
            let layers = if by_parent {
                let parent = layer(LayerKind::Null, at, [sx * 100.0, sy * 100.0]);
                let mut child = layer(kind, [0.0; 2], [100.0; 2]);
                child.parent = Some(parent.id);
                vec![child, parent]
            } else {
                vec![layer(kind, at, [sx * 100.0, sy * 100.0])]
            };
            let kept = draw(layers);
            let far = kept
                .iter()
                .zip(&plain)
                .filter(|(a, b)| a.abs_diff(**b) > 90);
            let far = far.count();
            assert!(far * 100 < lit, "{sx} by {sy}, {by_parent}: {far} of {lit}");
        }
    }
}
