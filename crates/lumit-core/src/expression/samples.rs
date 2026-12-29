use super::*;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Weak;

struct Sample {
    time: u64,
    layer: Option<Uuid>,
    comp: Uuid,
    slot: Slot,
    number: f64,
}

impl Sample {
    fn matches(&self, context: &ExpressionContext, comp: Uuid, slot: Slot) -> bool {
        self.time == context.comp_time.to_bits()
            && self.layer == context.layer
            && self.comp == comp
            && slot.axis == self.slot.axis
            && slot.seed == self.slot.seed
            && slot.language == self.slot.language
            && slot.values().iter().map(|n| n.to_bits()).eq(self
                .slot
                .values()
                .iter()
                .map(|n| n.to_bits()))
    }
}

#[derive(Default)]
struct Recent {
    document: Weak<Document>,
    samples: VecDeque<Sample>,
}

impl Recent {
    fn find(&mut self, context: &ExpressionContext, comp: Uuid, slot: Slot) -> Option<f64> {
        if !std::ptr::eq(self.document.as_ptr(), Arc::as_ptr(&context.document)) {
            self.samples.clear();
            self.document = Arc::downgrade(&context.document);
            return None;
        }
        self.samples
            .iter()
            .rev()
            .find(|s| s.matches(context, comp, slot))
            .map(|s| s.number)
    }

    fn keep(&mut self, context: &ExpressionContext, comp: Uuid, slot: Slot, number: f64) {
        const RECENT_SAMPLES: usize = 24;
        if self.samples.len() >= RECENT_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample {
            time: context.comp_time.to_bits(),
            layer: context.layer,
            comp,
            slot,
            number,
        });
    }
}

pub(super) struct Compiled {
    pub(super) code: script::parse::Program,
    recent: RefCell<Recent>,
}

type Read = Result<Rc<Compiled>, Rc<str>>;

thread_local! {

    static PROGRAMS: RefCell<HashMap<String, Read>> = RefCell::new(HashMap::new());
}

use super::MAX_CACHED_PROGRAMS;

pub(super) fn program_for(expression: &str) -> Read {
    if let Some(found) = PROGRAMS.with(|programs| programs.borrow().get(expression).cloned()) {
        return found;
    }
    let program = script::compile(expression)
        .map(|code| {
            Rc::new(Compiled {
                code,
                recent: RefCell::default(),
            })
        })
        .map_err(|why| Rc::from(why.as_str()));
    PROGRAMS.with(|programs| {
        let mut programs = programs.borrow_mut();
        if programs.len() >= MAX_CACHED_PROGRAMS {
            programs.clear();
        }
        programs.insert(expression.to_owned(), program.clone());
    });
    program
}

pub(super) fn run_javascript(
    expression: &str,
    context: Option<&ExpressionContext>,
    slot: Slot,
    vars: &[(&str, f64)],
) -> Result<script::Answer, String> {
    let _alone = OnLayer::none();
    let program = program_for(expression).map_err(|why| why.to_string())?;
    let detached;
    let context = match context {
        Some(context) => context,
        None => {
            detached = ExpressionContext::detached();
            &detached
        }
    };
    if context.current_depth >= MAXIMUM_DEPTH {
        return Err(
            "expressions nest more than a hundred deep — most likely two properties refer to \
             each other"
                .into(),
        );
    }
    script::run(&program.code, context, slot, vars)
}

pub(super) fn javascript_number(
    expression: &str,
    context: Option<&ExpressionContext>,
    slot: Slot,
) -> f64 {
    fn answer(out: script::Answer, slot: Slot) -> Option<f64> {
        match out {
            script::Answer::Number(n) => Some(n),
            script::Answer::List(list) => list.get(usize::from(slot.axis)).copied(),
            script::Answer::Text(_) => None,
        }
        .filter(|n| n.is_finite())
    }
    let fresh = || {
        run_javascript(expression, context, slot, &[])
            .ok()
            .and_then(|out| answer(out, slot))
    };
    let input = context
        .and_then(|ctx| Some((ctx, ctx.comp?)))
        .filter(|(ctx, _)| {
            ctx.current_depth == 0
                && ctx.inputs.is_none()
                && budget::at_root()
                && script::own_keys().is_none()
        });
    let read = || {
        let Some((ctx, comp)) = input else {
            return fresh();
        };
        let program = program_for(expression).ok()?;
        if let Some(number) = program.recent.borrow_mut().find(ctx, comp, slot) {
            return Some(number);
        }
        let _alone = OnLayer::none();
        let number = answer(script::run(&program.code, ctx, slot, &[]).ok()?, slot)?;
        if budget::reusable() {
            program.recent.borrow_mut().keep(ctx, comp, slot, number);
        }
        Some(number)
    };
    read().or(slot.own()).unwrap_or(-1.0)
}
