use super::*;

impl Default for MaskTrack {
    fn default() -> Self {
        MaskTrack {
            masks: Vec::new(),
            to_analysis: 1.0,
            bounds: Vec::new(),
        }
    }
}

impl MaskTrack {
    #[must_use]
    pub fn of(layer: &Layer, settings: AnalysisSettings, to_analysis: f64) -> Self {
        MaskTrack {
            masks: if settings.use_masks {
                layer.masks.clone()
            } else {
                Vec::new()
            },
            to_analysis,
            bounds: Vec::new(),
        }
    }

    #[must_use]
    pub fn within(self, outline: Vec<[f64; 2]>) -> Self {
        self.within_all(vec![outline])
    }

    #[must_use]
    pub fn within_all(mut self, outlines: Vec<Vec<[f64; 2]>>) -> Self {
        self.bounds = outlines;
        self
    }

    #[must_use]
    pub fn at(&self, t: f64) -> Vec<ExclusionMask> {
        let bounds = (!self.bounds.is_empty()).then(|| {
            ExclusionMask::from_contours(
                self.bounds
                    .iter()
                    .map(|outline| {
                        outline
                            .iter()
                            .map(|p| [p[0] * self.to_analysis, p[1] * self.to_analysis])
                            .collect()
                    })
                    .collect(),
                true,
            )
        });
        bounds.into_iter().chain(self.drawn(t)).collect()
    }

    pub(super) fn drawn(&self, t: f64) -> impl Iterator<Item = ExclusionMask> + '_ {
        let mask = move |m| ExclusionMask::from_mask(m, t, self.to_analysis);
        self.masks.iter().map(mask)
    }

    #[must_use]
    pub fn animated(&self) -> bool {
        self.masks.iter().any(|m| m.path_keys.len() > 1)
    }

    fn feed(&self, h: &mut blake3::Hasher) {
        for region in self.at(0.0) {
            feed_region(h, &region);
        }
        for mask in &self.masks {
            if mask.path_keys.len() < 2 {
                continue;
            }
            h.update(b"mask-anim/");
            for k in &mask.path_keys {
                h.update(&k.time.to_f64().to_le_bytes());
                feed_side(h, k.interp_in);
                feed_side(h, k.interp_out);
                feed_region(
                    h,
                    &ExclusionMask::from_mask(mask, k.time.to_f64(), self.to_analysis),
                );
            }
        }
    }
}

fn feed_region(h: &mut blake3::Hasher, region: &ExclusionMask) {
    let (contours, inverted) = region.outlines();
    h.update(b"mask/");
    h.update(&[u8::from(inverted)]);
    for points in contours {
        for point in points {
            h.update(&point[0].to_le_bytes());
            h.update(&point[1].to_le_bytes());
        }
    }
}

fn feed_side(h: &mut blake3::Hasher, side: lumit_core::anim::SideInterp) {
    use lumit_core::anim::SideInterp;
    let (tag, speed, influence) = match side {
        SideInterp::Hold => (0u8, 0.0, 0.0),
        SideInterp::Linear => (1, 0.0, 0.0),
        SideInterp::Bezier { speed, influence } => (2, speed, influence),
        SideInterp::Auto {
            clamped,
            speed,
            influence,
        } => (if clamped { 3 } else { 4 }, speed, influence),
        SideInterp::Dynamic(ease) => (
            5 + 3 * ease.kind as u8 + ease.direction as u8,
            ease.amplitude,
            ease.period,
        ),
    };
    h.update(&[tag]);
    h.update(&speed.to_le_bytes());
    h.update(&influence.to_le_bytes());
}
impl AnalysisKey {
    #[must_use]
    pub fn new(fingerprint: &Fingerprint, settings: AnalysisSettings, masks: &MaskTrack) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(&fingerprint.size.to_le_bytes());
        h.update(fingerprint.head_tail_hash.as_bytes());
        h.update(&settings.density.to_le_bytes());
        h.update(&[u8::from(settings.use_masks)]);
        if settings.follow != 0 {
            h.update(b"follow/");
            h.update(&settings.follow.to_le_bytes());
        }
        if let Some(focal) = settings.focal() {
            h.update(b"focal/");
            h.update(&focal.to_le_bytes());
        }
        masks.feed(&mut h);
        AnalysisKey(*h.finalize().as_bytes())
    }

    #[must_use]
    pub fn bake(effect: Uuid) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/bake/3/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(effect.as_bytes());
        AnalysisKey(*h.finalize().as_bytes())
    }

    #[must_use]
    pub fn points(fingerprint: &Fingerprint, analysis: &Analysis) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/points/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(&fingerprint.size.to_le_bytes());
        h.update(fingerprint.head_tail_hash.as_bytes());
        h.update(&[u8::from(analysis.blobs), u8::from(analysis.invert)]);
        h.update(&analysis.density.to_le_bytes());
        for v in [
            analysis.quality,
            analysis.spacing,
            analysis.window,
            analysis.threshold,
            analysis.min_area,
            analysis.max_area,
            analysis.max_distance,
        ] {
            h.update(&v.to_le_bytes());
        }
        AnalysisKey(*h.finalize().as_bytes())
    }

    fn within(self, a: f64, b: f64) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/frames/");
        h.update(&self.0);
        h.update(&a.to_le_bytes());
        h.update(&b.to_le_bytes());
        AnalysisKey(*h.finalize().as_bytes())
    }

    pub(crate) fn file_name(&self) -> String {
        let mut name = String::with_capacity(68);
        for byte in self.0 {
            name.push_str(&format!("{byte:02x}"));
        }
        name.push_str(".ltrk");
        name
    }
}
impl Job {
    #[must_use]
    pub fn within(mut self, range: Option<(f64, f64)>) -> Self {
        if let Some((a, b)) = range {
            self.key = self.key.map(|k| k.within(a, b));
        }
        self.range = range;
        self
    }
}
