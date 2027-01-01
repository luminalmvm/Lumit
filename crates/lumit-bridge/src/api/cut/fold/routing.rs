use super::*;
use lumit_core::model::Document;
use lumit_core::routes::AudioRoutes;

pub(super) fn carries_audio(doc: &Document, clip: &Clip) -> bool {
    clip.audible && (audio_effects(&clip.effects) || may_sound(doc, clip.source))
}

fn audio_effects(effects: &[lumit_core::model::EffectInstance]) -> bool {
    effects
        .iter()
        .any(|e| lumit_core::fx::builtins::is_audio_effect(&e.effect.match_name))
}

fn may_sound(doc: &Document, source: ClipSource) -> bool {
    let mut seen = HashSet::new();
    let mut next = vec![source];
    while let Some(source) = next.pop() {
        let id = match source {
            ClipSource::Footage(_) => return true,
            ClipSource::Solid(_) | ClipSource::Adjustment => continue,
            ClipSource::Comp(id) => id,
        };
        if !seen.insert(id) {
            continue;
        }
        let sounds = doc.comp(id).is_none_or(|c| {
            c.graph.is_some()
                || c.groups.iter().any(|g| audio_effects(&g.effects))
                || c.layers.iter().any(|l| {
                    l.audio_only
                        || audio_effects(&l.effects)
                        || audio_effects(&l.graph.nodes)
                        || match &l.kind {
                            LayerKind::Footage { .. } => true,
                            LayerKind::Precomp { comp } => {
                                next.push(ClipSource::Comp(*comp));
                                false
                            }
                            LayerKind::Sequence { clips } => {
                                clips.iter().filter(|clip| clip.audible).any(|clip| {
                                    next.push(clip.source);
                                    audio_effects(&clip.effects)
                                })
                            }
                            _ => false,
                        }
                })
        });
        if sounds {
            return true;
        }
    }
    false
}

pub(super) fn fixed(routes: &AudioRoutes) -> bool {
    routes
        .sends
        .iter()
        .all(|s| !s.pre && matches!(s.level_db.animation, lumit_core::anim::Animation::Static(_)))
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
            && !layer.audio_only
            && !audio_effects(&layer.effects)
            && !clips.any(|c| carries_audio(doc, c))
        {
            continue;
        }
        let mut current = layer.audio_routes.clone();
        current.sidechains.clear();
        current.layout = Default::default();
        if !fixed(&current) || routes.as_ref().is_some_and(|r| r != &current) {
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
