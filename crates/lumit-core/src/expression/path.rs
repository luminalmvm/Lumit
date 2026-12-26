use super::{program_for, script, ExpressionContext, MAXIMUM_DEPTH};
use crate::mask::BezierPath;

pub fn evaluate(expression: &str, context: &ExpressionContext) -> Result<BezierPath, String> {
    if context.current_depth >= MAXIMUM_DEPTH {
        return Err("expressions nest more than a hundred deep".into());
    }
    let program = program_for(expression).map_err(|why| why.to_string())?;
    script::run_path(&program.code, context)
}
