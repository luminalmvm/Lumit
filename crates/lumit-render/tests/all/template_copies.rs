//! **A copy of a graphics template draws its own values.**
//!
//! A template is a composition with controls, and each Precomp layer or clip
//! placing it can set them for itself. Nothing in the template's composition
//! changes when a copy sets a value, so the picture, the nested frame's name
//! and the frame's own name all have to follow the copy and not the
//! composition. This file is that claim made through the entry the Viewer and
//! the exporter both use.
//!
//! The template is a white card with one control, its opacity. Two copies sit
//! side by side in one frame, the left one set to nothing and the right one
//! left alone. A nested frame named by its composition alone would be one
//! picture for both: here the left half must be dark and the right half lit.

// A test binary: a failed setup step should stop this test, loudly, and the
// no-panic rule of docs/14 is about the engine's own paths.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
use lumit_core::fx::effects::template as values;
use lumit_core::model::{
    Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, TransformGroup, TransformProp,
};
use lumit_core::ops::apply;
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::template::{Control, ControlKind, Target, Template, Value};
use lumit_core::time::{Duration, FrameRate, Rational};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

/// The card is this wide and the frame twice it, so two copies fill a frame.
const CARD: u32 = 32;
const HEIGHT: u32 = 64;

fn layer(name: &str, kind: LayerKind) -> Layer {
    base_layer(name.into(), kind, Rational::ONE, TransformGroup::default())
}

fn comp_of(doc: &mut Document, name: &str, width: u32, layers: Vec<Layer>) -> Uuid {
    let settings = CompSettings {
        name: name.into(),
        width,
        height: HEIGHT,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::ONE),
        ..CompSettings::default()
    };
    let (id, ops) = new_comp_ops(doc, settings, None);
    for op in &ops {
        apply(doc, op).unwrap();
    }
    doc.comp_mut(id).unwrap().layers = layers;
    id
}

#[derive(Clone, Copy, PartialEq)]
enum Copy {
    Follows,
    Hidden,
}

fn project(left: Copy, right: Option<Copy>, as_clip: bool) -> (Arc<Document>, Uuid) {
    let card = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: card,
        name: "card".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: CARD,
        height: HEIGHT,
        extra: serde_json::Map::new(),
    }));
    let plate = layer("card", LayerKind::Solid { def: card });
    let control = Control::new(
        "opacity".into(),
        "Opacity".into(),
        ControlKind::Number,
        Target::Transform {
            layer: plate.id,
            props: vec![TransformProp::Opacity],
        },
    );
    let template = Template {
        controls: vec![control.clone()],
        ..Template::default()
    };
    let inner_id = comp_of(&mut doc, "template", CARD, vec![plate]);
    let inner = doc.comp_mut(inner_id).unwrap();
    inner.set_template(Some(&template));

    let values_of = |copy: Copy| {
        (copy == Copy::Hidden).then(|| {
            let mut inst = values::instance_for(inner_id, &template);
            assert!(values::set_value(&mut inst, &control, &Value::Number(0.0)));
            inst
        })
    };
    let layers = if as_clip {
        let second = Rational::new(1, 1).unwrap();
        let mut clip = Clip::new(
            ClipSource::Comp(inner_id),
            Rational::ZERO,
            second,
            Rational::ZERO,
            second,
        );
        clip.inputs = values_of(left);
        vec![layer(
            "cut",
            LayerKind::Sequence {
                clips: vec![clip].into(),
            },
        )]
    } else {
        let mut first = layer("left", LayerKind::Precomp { comp: inner_id });
        first.graph_inputs = values_of(left);
        let mut layers = vec![first];
        if let Some(right) = right {
            let mut second = layer("right", LayerKind::Precomp { comp: inner_id });
            second.transform.position_x = Property::fixed(f64::from(CARD));
            second.graph_inputs = values_of(right);
            layers.push(second);
        }
        layers
    };
    let parent_id = comp_of(&mut doc, "parent", CARD * 2, layers);
    (Arc::new(doc), parent_id)
}

fn halves(rgba: &[u8]) -> (bool, bool) {
    let width = (CARD * 2) as usize;
    let at = |x: usize| rgba[((HEIGHT as usize / 2) * width + x) * 4] > 128;
    (at(CARD as usize / 2), at(CARD as usize + CARD as usize / 2))
}

#[test]
fn each_copy_of_a_template_draws_the_values_it_set() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut render = |left: Copy, right: Option<Copy>, as_clip: bool| {
        let (doc, comp) = project(left, right, as_clip);
        halves(&r.render_rgba(&doc, comp, 3, 1.0).expect("the render").0)
    };

    assert_eq!(
        render(Copy::Hidden, Some(Copy::Follows), false),
        (false, true),
        "the copy set to nothing is dark and the copy left alone is lit"
    );
    assert_eq!(
        render(Copy::Follows, Some(Copy::Hidden), false),
        (true, false),
        "and the other way round, with the first frame's textures still kept"
    );
    assert_eq!(
        render(Copy::Follows, Some(Copy::Follows), false),
        (true, true),
        "a copy that sets nothing shows the template"
    );

    assert_eq!(
        render(Copy::Follows, None, true),
        (true, false),
        "a clip that sets nothing shows the template"
    );
    assert_eq!(
        render(Copy::Hidden, None, true),
        (false, false),
        "a clip's value reaches its picture"
    );
}
