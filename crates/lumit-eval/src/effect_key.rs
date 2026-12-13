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
