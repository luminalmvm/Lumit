use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use uuid::Uuid;

use super::{ArenaPool, Eval, EVAL_BUDGET};
use crate::expression::ExpressionContext;
use crate::fx::points::{self, PointsStream};
use crate::fx::registry::AudioTap;
use crate::graph::LayerGraph;
use crate::model::EffectInstance;

#[derive(Default)]
pub struct StreamMemo {
    made: RefCell<Vec<(Uuid, u64, Rc<PointsStream>)>>,
}

impl StreamMemo {
    #[allow(clippy::too_many_arguments)]
    pub fn effect(
        &self,
        graph: &LayerGraph,
        effect: Uuid,
        (now, t): (f64, f64),
        context: Arc<ExpressionContext>,
        audio: Option<&dyn AudioTap>,
        projection: points::Projection,
        stack: Option<&[EffectInstance]>,
        clone: (u32, u32),
    ) -> Option<Rc<PointsStream>> {
        let ev = self.walk(graph, (now, t), context, audio, projection, stack, clone);
        let stream = ev.stream(effect, t, 0)?;
        self.keep(effect, t, &stream);
        Some(stream)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn driver(
        &self,
        graph: &LayerGraph,
        node: Uuid,
        (now, t): (f64, f64),
        context: Arc<ExpressionContext>,
        audio: Option<&dyn AudioTap>,
        projection: points::Projection,
        stack: Option<&[EffectInstance]>,
        clone: (u32, u32),
    ) -> Option<Rc<PointsStream>> {
        let ev = self.walk(graph, (now, t), context, audio, projection, stack, clone);
        let stream = ev.tap_stream(node, t, 0)?;
        self.keep(node, t, &stream);
        Some(stream)
    }

    #[allow(clippy::too_many_arguments)]
    fn walk<'a>(
        &self,
        graph: &'a LayerGraph,
        (now, t): (f64, f64),
        context: Arc<ExpressionContext>,
        audio: Option<&'a dyn AudioTap>,
        projection: points::Projection,
        stack: Option<&'a [EffectInstance]>,
        clone: (u32, u32),
    ) -> Eval<'a> {
        let made = self.made.borrow();
        let ready = made.iter().filter(|(_, at, _)| *at == t.to_bits());
        Eval {
            graph,
            context,
            audio,
            frame_t: now,
            projection,
            budget: Cell::new(EVAL_BUDGET),
            streams: RefCell::new(
                ready
                    .map(|(id, at, s)| ((*id, *at), Rc::clone(s)))
                    .collect(),
            ),
            arenas: RefCell::new(ArenaPool::default()),
            cross: true,
            stack,
            clone,
            point: None,
            cloud: None,
        }
    }

    fn keep(&self, id: Uuid, t: f64, stream: &Rc<PointsStream>) {
        let mut made = self.made.borrow_mut();
        if !made.iter().any(|(k, at, _)| *k == id && *at == t.to_bits()) {
            made.push((id, t.to_bits(), Rc::clone(stream)));
        }
    }
}

pub(super) type StreamAt = ((Uuid, u64), Rc<PointsStream>);

impl Eval<'_> {
    pub(super) fn kept(&self, id: Uuid, t: f64) -> Option<Rc<PointsStream>> {
        let streams = self.streams.borrow();
        let found = streams.iter().find(|(key, _)| *key == (id, t.to_bits()));
        found.map(|(_, stream)| Rc::clone(stream))
    }

    pub(super) fn keep(&self, id: Uuid, t: f64, stream: &Rc<PointsStream>) {
        let mut streams = self.streams.borrow_mut();
        streams.push(((id, t.to_bits()), Rc::clone(stream)));
    }
}
