use super::*;
use lumit_core::routes::AudioRoutes;

pub(super) struct Sound<'a> {
    pub(super) clip: &'a Clip,
    pub(super) routes: &'a AudioRoutes,
}

pub(super) fn sound_placement<'a>(
    parent: &'a Edit<'_>,
    wrapper: &'a Clip,
    owner: &'a Layer,
    inner: &Composition,
) -> Result<Option<Sound<'a>>, BridgeFoldIssue> {
    use BridgeFoldIssue::{OccurrenceTiming, PlacementEffects, SoundRouting};
    if inner.master_volume_db != 0.0 || inner.master_keys.is_some() {
        return Err(SoundRouting);
    }
    let (layer, sound) = if wrapper.audible && owner.switches.audible {
        (owner, wrapper)
    } else {
        let mut matched = parent
            .rows
            .iter()
            .filter(|row| row.audio_only)
            .flat_map(|row| {
                row.clips
                    .iter()
                    .filter(|c| wrapper.shares_placement(c))
                    .map(move |clip| (row, clip))
            });
        let Some((row, sound)) = matched.next() else {
            return Ok(None);
        };
        let layer = parent
            .comp
            .layers
            .iter()
            .find(|l| l.id == row.id)
            .ok_or(SoundRouting)?;
        if matched.next().is_some() || !sound.audible || !layer.switches.audible {
            return Err(SoundRouting);
        }
        if !transparent_placement(sound)
            || !sound.effects.is_empty()
            || row.clips.iter().any(|c| {
                c.id != sound.id && c.audible && covers(c, sound.place_start, sound.place_end())
            })
        {
            return Err(PlacementEffects);
        }
        let picture = Clock::of(wrapper).ok_or(OccurrenceTiming)?;
        if !Clock::of(sound).is_some_and(|clock| picture.same_mapping(clock)) {
            return Err(OccurrenceTiming);
        }
        (layer, sound)
    };
    let routes = &layer.audio_routes;
    if !neutral_sound(layer)
        || !routes.layout.is_stereo()
        || !routes.sidechains.is_empty()
        || !routing::fixed(routes)
        || parent.comp.layers.iter().any(|l| {
            l.duck.as_ref().is_some_and(|d| d.behind == layer.id)
                || l.audio_routes
                    .sidechains
                    .iter()
                    .any(|r| r.source == layer.id)
        })
        || parent
            .comp
            .groups
            .iter()
            .any(|g| g.members.contains(&layer.id) && !g.effects.is_empty())
    {
        return Err(SoundRouting);
    }
    Ok(Some(Sound {
        clip: sound,
        routes,
    }))
}

impl Crossing<'_> {
    pub(super) fn route(&self, out: &mut Layer, audible: bool) -> Result<(), BridgeFoldIssue> {
        let routes = &mut out.audio_routes;
        let bus = self.sound.as_ref().filter(|_| audible).map(|s| s.routes);
        if self.into && audible {
            let outer = bus.ok_or(BridgeFoldIssue::SoundRouting)?;
            if routes.output != outer.output || routes.sends != outer.sends {
                return Err(BridgeFoldIssue::SoundRouting);
            }
            routes.output = None;
            routes.sends.clear();
        } else {
            if routes.output.is_some() || !routes.sends.is_empty() {
                return Err(BridgeFoldIssue::SoundRouting);
            }
            if let Some(outer) = bus {
                routes.output = outer.output;
                routes.sends.clone_from(&outer.sends);
            }
        }
        Ok(())
    }

    pub(super) fn carrier(
        &self,
        rows: &HashSet<Uuid>,
        from: Rational,
        to: Rational,
    ) -> Result<Option<Uuid>, BridgeFoldIssue> {
        use BridgeFoldIssue::LayerLink;
        let outer = self.outer;
        if outer.parent.is_none() && outer.matte.is_none() {
            return Ok(None);
        }
        let comp = &self.source.comp;
        let mut pictures = comp
            .layers
            .iter()
            .filter(|l| !l.audio_only && rows.contains(&l.id));
        let Some(pic) = pictures.next() else {
            return Ok(None);
        };
        if pictures.next().is_some() {
            return Err(LayerLink);
        }
        if outer.matte.is_some() {
            let (start, end) = if self.into {
                (self.shift(from)?, self.shift(to)?)
            } else {
                (from, to)
            };
            if self.inner.comp.layers.iter().any(|l| {
                !self.native.contains(&l.id)
                    && visible_during(self.inner, l, start, end, &self.selected)
            }) {
                return Err(LayerLink);
            }
        }
        if self.into {
            if pic.parent != outer.parent
                || pic.matte != outer.matte
                || comp
                    .layers
                    .iter()
                    .any(|l| l.parent == Some(pic.id) || l.matte.is_some_and(|m| m.layer == pic.id))
                || matches!(&pic.kind, LayerKind::Sequence { clips }
                    if clips.iter().any(|c| !self.selected.contains(&c.id)))
            {
                return Err(LayerLink);
            }
            return Ok(Some(pic.id));
        }
        if pic.matte.is_some() || pic.parent.is_some() {
            return Err(LayerLink);
        }
        Ok(None)
    }
}
