use crate::draw::{
    CompLayerDraw, DrawSource, LayerInputDraw, NestedInputDraw, PlaneDraw, RotoMatteDraw,
};

pub struct GraphDraw {
    pub width: u32,
    pub height: u32,
    pub steps: Vec<GraphStep>,
    pub room: u32,
    pub output: Option<usize>,
    pub elsewhen: Vec<Elsewhen>,
}

impl GraphDraw {
    pub(crate) fn shows_nothing(&self, step: Option<usize>) -> bool {
        let Some(at) = step else {
            return true;
        };
        match self.steps.get(at) {
            Some(GraphStep::Picture(LayerInputDraw::Absent)) => true,
            Some(GraphStep::Picture(LayerInputDraw::Layer(d))) => {
                d.nested.as_ref().is_some_and(|n| n.draws.is_empty())
            }
            Some(GraphStep::Read(d)) => {
                matches!(&d.source, DrawSource::Nested { draws, .. } if draws.is_empty())
            }
            Some(GraphStep::Fx {
                input: Some(input), ..
            }) if *input < at => self.shows_nothing(Some(*input)),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Elsewhen {
    pub step: usize,
    pub nth: usize,
    pub at: lumit_core::comp_graph::time::At,
}

pub type NeighbourStep = (
    i32,
    Option<usize>,
    Option<(i32, lumit_core::fx::temporal::FlowWant)>,
);

#[derive(Debug, Clone, Default)]
pub struct Around {
    pub neighbours: Vec<NeighbourStep>,
    pub moments: Vec<Option<usize>>,
}

pub enum GraphStep {
    Provided,
    Picture(LayerInputDraw),
    Read(Box<CompLayerDraw>),
    SceneDepth(Box<NestedInputDraw>),
    Fx {
        input: Option<usize>,
        ops: lumit_core::fx::params::ResolvedStack,
        fx_ids: Vec<uuid::Uuid>,
        matte: Option<usize>,
        picture: Option<usize>,
        picture_depth: bool,
        colour_tables: Vec<Option<crate::colour::TableRequest>>,
        flare_lens_files: Vec<Option<lumit_core::fx::lens::LensSource>>,
        roto: Option<RotoMatteDraw>,
        plane: Option<Box<PlaneDraw>>,
        baked_from: Option<usize>,
        points: Vec<lumit_core::fx::points::schedule::PointsSchedule>,
        mask_paths: Vec<lumit_core::mask::MaskPolyline>,
        around: Option<Box<Around>>,
    },
    Average {
        input: Option<usize>,
        samples: Vec<Option<usize>>,
        matte: Option<usize>,
        shutter: Shutter,
    },
    Merge {
        a: Option<usize>,
        b: Option<usize>,
        mode: u32,
        opacity: f32,
    },
    Switch {
        inputs: Vec<Option<usize>>,
        index: i64,
    },
    Dissolve {
        input: Option<usize>,
        output: Option<usize>,
        mode: u32,
        mix: f32,
        matte: Option<usize>,
        channel: Option<u32>,
        invert: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct Shutter {
    pub mix: (u32, f32),
    pub matte_channel: u32,
    pub matte_invert: bool,
    pub anchor: f32,
}
