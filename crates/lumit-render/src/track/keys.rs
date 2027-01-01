use super::*;
use lumit_core::fx::effects::camera_track::Removed;

/// Bump when the record's meaning changes. Old files then hash to a different
/// name and are simply never asked for, which is the same disposal the frame
/// cache's algorithm version performs.
///
/// **2** added the clip's own frame count, which is what makes a cached solve
/// still able to say it is a partial one (a version 1 record could not, and a
/// solve that read back as complete would be a lie the sidecar told).
///
/// **3** made the body an [`Answer`] rather than a bare `CameraSolve`, so a
/// planar track is cached in the same folder under the same rules.
/// Every version 2 record is orphaned by it — a re-analysis each, once — which
/// is the disposal this constant exists to perform.
///
/// **4** gave each solved point the frames it was seen on, for the overlay.
pub(super) const FORMAT_VERSION: u16 = 4;

/// `LUMTRK\0` — read before anything is deserialised, so a file that is not one
/// of ours is refused rather than fed to a decoder.
pub(super) const MAGIC: &[u8; 7] = b"LUMTRK\0";

impl Default for MaskTrack {
    fn default() -> Self {
        MaskTrack {
            masks: Vec::new(),
            to_analysis: 1.0,
            bounds: Vec::new(),
        }
    }
}

/// The exclusion regions of one run, **as they move**.
///
/// The layer's own masks, kept as masks rather than as one flattened set, so the
/// analysis can ask what shape each of them has at each frame's own moment. A
/// mask drawn round a mover is keyframed to follow it, and a tracker that took
/// the shape it starts on would exclude the wrong part of every frame after the
/// first.
///
/// **The factor is usually one** (§5b's seventh deviation): a mask's vertices are
/// in the layer's own pixel coordinates, and for a footage layer those *are* the
/// source raster, which is what the tracker works in, so nothing
/// converts. A Precomp layer analysed at a reduced raster is the one exception,
/// and it hands its render scale in as `to_analysis`.
///
/// **The clock is the source's own.** Source frame `n` is read at layer time
/// `n / fps`, which is exact for the ordinary case and is what the old
/// flatten-at-zero was the `n = 0` instance of. A retime between layer time and
/// source time is not inverted — the analysis is of the *file*, from its first
/// frame at its own rate, and one clip is in many layers with many retimes,
/// only one of which could be honoured.
///
/// **The bounds are one region.** Several outlines are one region with several
/// contours, never several regions: regions are unioned as exclusions, so two
/// inverted boxes would forbid everything outside either of them.
impl MaskTrack {
    /// The exclusion regions `layer` contributes, or none when the effect's
    /// *Use masks* is off. `to_analysis` scales the layer's own pixels into the
    /// ones the analysis reads — one for footage.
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

    /// The same regions, plus a **boundary** the tracker may not leave — a
    /// Planar track's quad. An *inverted* region is what "work only
    /// inside this shape" already means, so the quad needs no mechanism
    /// of its own.
    #[must_use]
    pub fn within(self, outline: Vec<[f64; 2]>) -> Self {
        self.within_all(vec![outline])
    }

    /// The same, for a boundary made of several pieces — a two-point track's
    /// search boxes. They become one region of several contours, which reads as
    /// "inside any of them".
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

    /// Whether any of the masks changes shape over the run. False — the
    /// ordinary case — lets the analysis flatten once for the whole clip
    /// instead of once per frame.
    #[must_use]
    pub fn animated(&self) -> bool {
        self.masks.iter().any(|m| m.path_keys.len() > 1)
    }

    /// Feed the geometry into the analysis key.
    ///
    /// The still shapes go in exactly as they always did, so every solve already
    /// in the sidecar for an unanimated mask keeps the name it was filed under.
    /// A **keyed** path then adds its own keys — each one's moment, its shape,
    /// and the eases either side of it, which are what decide every shape in
    /// between. Without that the key would name only the shape at zero, and an
    /// animation edited after an analysis would read its own stale solve back
    /// as if nothing had changed.
    fn feed(&self, h: &mut blake3::Hasher) {
        // The boundary is in `at`, so a quad moving changes the key and a
        // re-drawn quad cannot read the old quad's answer back.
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
        SideInterp::Dynamic(ease) => {
            h.update(&ease.damping.to_le_bytes());
            (
                5 + 3 * ease.kind as u8 + ease.direction as u8,
                ease.amplitude,
                ease.period,
            )
        }
    };
    h.update(&[tag]);
    h.update(&speed.to_le_bytes());
    h.update(&influence.to_le_bytes());
}

/// What names one analysis: the file's content, the settings it was analysed
/// under, and this module's own format version.
///
/// A blake3 of all three, so the sidecar is one flat folder of fixed-length
/// names — the media index's shape, for the media index's reason.
impl AnalysisKey {
    /// The key for `fingerprint` analysed at `settings` with `masks`.
    ///
    /// The masks are hashed as geometry, not as ids: two different masks that
    /// flatten to the same outline exclude the same pixels and deserve the same
    /// cached answer, and renaming one deserves not to throw it away. What
    /// exactly goes in — including the animation, since the analysis honours it
    /// — is [`MaskTrack::feed`].
    #[must_use]
    pub fn new(fingerprint: &Fingerprint, settings: AnalysisSettings, masks: &MaskTrack) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(&fingerprint.size.to_le_bytes());
        h.update(fingerprint.head_tail_hash.as_bytes());
        h.update(&settings.density.to_le_bytes());
        h.update(&[u8::from(settings.use_masks)]);
        // Fed only when it is not the surface, so every answer already in a
        // sidecar keeps the name it was filed under. What it guards against is
        // narrow but real: a one-point box and a quad drawn to the same outline
        // are the same geometry asked two different questions.
        if settings.follow != 0 {
            h.update(b"follow/");
            h.update(&settings.follow.to_le_bytes());
        }
        // The same, so a track with the row at nought keeps its name too.
        if let Some(focal) = settings.focal() {
            h.update(b"focal/");
            h.update(&focal.to_le_bytes());
        }
        masks.feed(&mut h);
        AnalysisKey(*h.finalize().as_bytes())
    }

    /// The key for a Bake points bake: the project and the instance it was
    /// baked for and nothing else, so one instance has one file and a new bake
    /// replaces the old. What it was baked from is inside the file, where Auto
    /// checks it, and Read hands the file on whatever it says.
    #[must_use]
    pub fn bake(doc: Uuid, effect: Uuid) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(&Self::older_bake(effect).0);
        h.update(doc.as_bytes());
        AnalysisKey(*h.finalize().as_bytes())
    }

    pub(super) fn bake_on_disk(doc: Uuid, effect: Uuid) -> Self {
        let (own, older) = (Self::bake(doc, effect), Self::older_bake(effect));
        let there = |key: Self| cache_dir().is_some_and(|d| d.join(key.file_name()).is_file());
        if there(older) && !there(own) {
            older
        } else {
            own
        }
    }

    pub(super) fn older_bake(effect: Uuid) -> Self {
        let mut h = blake3::Hasher::new();
        // The 3 is the layout of the file. A file in an older layout has
        // another name, so it is never asked for.
        h.update(b"lumit-track/bake/3/");
        h.update(&FORMAT_VERSION.to_le_bytes());
        h.update(effect.as_bytes());
        AnalysisKey(*h.finalize().as_bytes())
    }

    /// The key for a Track points analysis: the file's content and every row
    /// the analysis reads. Which footage item shows the file is left out, so
    /// two projects on the same clip share one analysis.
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

    pub(super) fn without(self, removed: &[Removed]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"lumit-track/removed/");
        h.update(&self.0);
        for r in removed {
            h.update(&r.track.to_le_bytes());
            for v in [r.frame, r.at[0], r.at[1]] {
                h.update(&v.to_le_bytes());
            }
        }
        AnalysisKey(*h.finalize().as_bytes())
    }

    fn beside(self, what: &[u8]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(what);
        h.update(&self.0);
        AnalysisKey(*h.finalize().as_bytes())
    }

    pub(super) fn tracks(self) -> Self {
        self.beside(b"lumit-track/tracks/")
    }

    pub(super) fn misfits(self) -> Self {
        self.beside(b"lumit-track/misfits/")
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
    /// This job limited to `range`, from [`lumit_core::planes::source_span`].
    /// A limited run is another answer, so it is filed under another name, and
    /// All frames keeps the name it always had.
    #[must_use]
    pub fn within(mut self, range: Option<(f64, f64)>) -> Self {
        if let Some((a, b)) = range {
            self.key = self.key.map(|k| k.within(a, b));
        }
        self.range = range;
        self
    }
}
