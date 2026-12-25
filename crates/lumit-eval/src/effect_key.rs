pub(super) fn header(h: &mut blake3::Hasher, e: &lumit_core::model::EffectInstance) {
    h.update(&[match e.effect.namespace {
        lumit_core::model::EffectNamespace::Builtin => 0,
        lumit_core::model::EffectNamespace::Ofx => 1,
        lumit_core::model::EffectNamespace::Lfx => 2,
        lumit_core::model::EffectNamespace::Placeholder => 3,

        lumit_core::model::EffectNamespace::Clap => 4,
    }]);
    h.update(e.effect.match_name.as_bytes());
    h.update(&e.effect.version.to_le_bytes());

    if !e.sample_temporally {
        h.update(b"no-temporal-sample/");
    }
    if lumit_core::sequence::effect_stack::is_intrinsic(e) {
        h.update(b"clip-placement/");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    h: &mut blake3::Hasher,
    src: &lumit_core::model::Layer,
    comp: &super::Composition,
    doc: &std::sync::Arc<super::Document>,
    (t, lt): (f64, f64),
    quality: super::Quality,
    stamper: &dyn super::SourceStamper,
    visited: &mut Vec<uuid::Uuid>,
) -> Option<()> {
    if !src.switches.fx {
        return Some(());
    }
    let effective = lumit_core::sequence::transition::read_at(doc, src, lt);
    let source = effective.as_ref().unwrap_or(src);
    super::feed_effect_stack(
        h,
        true,
        &source.effects,
        Some((source, t)),
        comp,
        doc,
        t,
        lt,
        quality,
        stamper,
        visited,
        false,
    )
}
