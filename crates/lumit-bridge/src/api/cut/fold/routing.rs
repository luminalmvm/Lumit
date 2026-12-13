use super::*;
use lumit_core::model::Document;
use lumit_core::routes::AudioRoutes;

fn may_sound(doc: &Document, source: &ClipSource, seen: &mut HashSet<Uuid>) -> bool {
    match source {
        ClipSource::Footage(_) => true,
        ClipSource::Solid(_) | ClipSource::Adjustment => false,
        ClipSource::Comp(id) => {
            if !seen.insert(*id) {
                return false;
            }
            doc.comp(*id).is_some_and(|c| {
                c.graph.is_some()
                    || c.layers
                        .iter()
                        .filter(|l| l.switches.audible)
                        .any(|l| match &l.kind {
                            LayerKind::Footage { .. } => true,
                            LayerKind::Precomp { comp } => {
                                may_sound(doc, &ClipSource::Comp(*comp), seen)
                            }
                            LayerKind::Sequence { clips } => clips
                                .iter()
                                .any(|clip| clip.audible && may_sound(doc, &clip.source, seen)),
                            _ => !l.effects.is_empty(),
                        })
            })
        }
    }
}

pub(super) fn shared(
    edit: &Edit<'_>,
    doc: &Document,
    chosen: &HashSet<Uuid>,
) -> Result<AudioRoutes, BridgeFoldIssue> {
    let tracks: Vec<_> = edit
        .comp
        .layers
        .iter()
        .filter_map(|l| {
            let LayerKind::Sequence { clips } = &l.kind else {
                return None;
            };
            let picked = clips.iter().filter(|c| chosen.contains(&c.id));
            Some((l, picked))
        })
        .collect();
    if tracks
        .iter()
        .all(|(l, cs)| l.audio_routes.is_master() || cs.clone().next().is_none())
    {
        return Ok(AudioRoutes::default());
    }
    let mut routes = None;
    for (layer, mut clips) in tracks {
        if clips.clone().next().is_none() {
            continue;
        }
        if layer.audio_routes.is_master()
            && layer.effects.is_empty()
            && !clips.any(|c| c.audible && may_sound(doc, &c.source, &mut HashSet::new()))
        {
            continue;
        }
        let mut current = layer.audio_routes.clone();
        current.sidechains.clear();
        current.layout = Default::default();
        if current.sends.iter().any(|s| {
            s.pre || !matches!(s.level_db.animation, lumit_core::anim::Animation::Static(_))
        }) || routes.as_ref().is_some_and(|r| r != &current)
        {
            return Err(BridgeFoldIssue::SoundRouting);
        }
        routes = Some(current);
    }
    Ok(routes.unwrap_or_default())
}

impl BridgeError {
    #[frb(sync)]
    pub fn changes_sound_routing(&self) -> bool {
        matches!(
            self,
            Self::OpError(lumit_core::ops::OpError::InvalidRoute(
                lumit_core::routes::RouteError::CompositionBoundary
            ))
        )
    }
}
