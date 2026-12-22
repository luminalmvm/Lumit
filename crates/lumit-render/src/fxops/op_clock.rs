use lumit_core::fx::builtins::LFX_MATCH_PREFIX;
use lumit_core::fx::params::ResolvedFx;

pub(super) fn feed(resolved: &ResolvedFx<'_>, h: &mut blake3::Hasher) {
    resolved.feed_hash(&mut |b| {
        h.update(b);
    });
    let name = resolved.def.schema().match_name;
    if name == "custom_shader" || name.starts_with(LFX_MATCH_PREFIX) {
        h.update(resolved.instance.as_bytes());
        h.update(&resolved.lt.to_le_bytes());
    }
}
