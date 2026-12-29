use std::sync::{Arc, OnceLock};

use crate::expression::ExpressionContext;
use crate::fx::registry::AudioTap;
use crate::model::{Composition, Document};

pub type Lender = fn(&Arc<Document>, &Composition, f64, &mut dyn FnMut(&dyn AudioTap));

static LENDER: OnceLock<Lender> = OnceLock::new();

pub fn lend(lender: Lender) {
    let _ = LENDER.set(lender);
}

pub fn heard<T>(context: &ExpressionContext, read: impl Fn(Option<&dyn AudioTap>) -> T) -> T {
    let mut out = None;
    let comp = context.comp.and_then(|id| context.document.comp(id));
    if let (Some(lender), Some(comp)) = (LENDER.get(), comp) {
        lender(&context.document, comp, context.comp_time, &mut |tap| {
            out = Some(read(Some(tap)));
        });
    }
    out.unwrap_or_else(|| read(None))
}
