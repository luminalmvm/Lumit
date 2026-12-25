use super::*;

impl EffectSchema {
    #[must_use]
    pub fn matte_channel(&self) -> bool {
        self.params.iter().any(|p| p.id == MATTE_CHANNEL_PARAM)
    }

    #[must_use]
    pub fn blend(&self) -> bool {
        self.params.iter().any(|p| {
            p.id == BLEND_PARAM
                && matches!(
                    p.kind,
                    ParamKind::Choice { options, .. }
                        if options == crate::model::BlendMode::NAMES
                )
        })
    }

    pub fn pairs(&self) -> impl Iterator<Item = ParamPair> + '_ {
        self.params.windows(2).filter_map(|w| {
            let stem = w[0].id.strip_suffix("_x")?;
            let y = w[1].id.strip_suffix("_y")?;
            (y == stem
                && matches!(w[0].kind, ParamKind::Float { .. })
                && matches!(w[1].kind, ParamKind::Float { .. }))
            .then_some(ParamPair {
                stem,
                x: w[0].id,
                y: w[1].id,
            })
        })
    }

    pub fn place_pairs(&self) -> impl Iterator<Item = ParamPair> + '_ {
        let px = |id: &str| {
            self.params
                .iter()
                .any(|row| row.id == id && row.unit == Unit::Px)
        };
        self.pairs().filter(move |pair| {
            px(pair.x) && px(pair.y) && !is_distance(self.match_name, pair.stem)
        })
    }

    #[must_use]
    pub fn drags_as_a_point(&self, pair: &ParamPair) -> bool {
        let moves_the_picture = matches!(pair.stem, "shift" | "offset" | "position");
        moves_the_picture || !is_distance(self.match_name, pair.stem)
    }

    pub fn mask_path(&self) -> Option<(&'static str, bool)> {
        self.mask_paths().next()
    }

    pub fn mask_paths(&self) -> impl Iterator<Item = (&'static str, bool)> + '_ {
        self.params.iter().filter_map(|p| match p.kind {
            ParamKind::MaskPath { self_default } => Some((p.id, self_default)),
            _ => None,
        })
    }

    #[must_use]
    pub fn mask_path_count(&self) -> usize {
        self.mask_paths().count()
    }

    #[must_use]
    pub fn layer_input(&self) -> Option<&'static str> {
        self.layer_inputs().next()
    }

    pub fn layer_inputs(&self) -> impl Iterator<Item = &'static str> + '_ {
        let matte = self.matte.param();
        self.params
            .iter()
            .filter(move |p| matches!(p.kind, ParamKind::Layer { .. }) && Some(p.id) != matte)
            .map(|p| p.id)
    }
}
