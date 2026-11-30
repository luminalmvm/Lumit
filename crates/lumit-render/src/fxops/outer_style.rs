use super::{combine, LayerInput, Tex};
use lumit_core::fx::params::{ResolvedFx, ResolvedStack};
use lumit_core::fx::styles::style_is_outer;
use uuid::Uuid;

pub(super) fn held_limit(
    ops: &ResolvedStack,
    mattes: &[LayerInput],
    kept_for: &[Uuid],
    limit: usize,
) -> usize {
    let limit = ops
        .iter()
        .position(|op| kept_for.contains(&op.instance))
        .map_or(limit, |i| limit.min(i + 1));
    let mut outers = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| style_is_outer(op.def.schema().match_name));
    let limit = match (outers.next(), outers.next()) {
        (Some((first, _)), Some(_)) => limit.min(first),
        _ => limit,
    };
    combine::key_limit(ops, mattes, limit)
}

pub(super) fn shape(
    node: &ResolvedFx<'_>,
    tex: &Tex,
    spent: &mut Option<Tex>,
    kept: &mut Vec<(Uuid, Tex)>,
) -> Option<Tex> {
    if !style_is_outer(node.def.schema().match_name) {
        return None;
    }
    if let Some((_, shape)) = kept.iter().find(|(id, _)| id.is_nil()) {
        return Some(shape.clone());
    }
    spent.take_if(|spent| spent == tex);
    kept.push((Uuid::nil(), tex.clone()));
    Some(tex.clone())
}
