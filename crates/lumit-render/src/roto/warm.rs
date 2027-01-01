use super::*;

pub(super) fn warm_job_for_comp(fx: &EffectInstance, doc: Uuid, comp: Uuid) -> RotoJob {
    let block = fx.roto.clone().unwrap_or_default();
    let mut settings = RotoSettings::of(fx);
    if settings.segments() {
        settings.identity = lumit_ml::segment::installed_identity().unwrap_or_default();
    }
    RotoJob {
        instance: fx.id,
        key: Some(RotoKey::rendered(doc, fx.id, comp, &block, settings)),
        settings,
        block,
        open: Box::new(|| None),
        model: Box::new(open_segment),
        propagate: false,
        stop_after: None,
        range: None,
    }
}
