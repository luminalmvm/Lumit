use super::*;
use lumit_core::model::LayerKind;
use lumit_core::retime::Interpolation;

impl ExportPreset {
    pub const ALL: [ExportPreset; 5] = [
        ExportPreset::Custom,
        ExportPreset::Youtube1080p60,
        ExportPreset::Youtube1440p60,
        ExportPreset::Youtube4k60,
        ExportPreset::Vertical1080p60,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ExportPreset::Custom => "Custom (comp size)",
            ExportPreset::Youtube1080p60 => "YouTube 1080p60",
            ExportPreset::Youtube1440p60 => "YouTube 1440p60",
            ExportPreset::Youtube4k60 => "YouTube 4K60",
            ExportPreset::Vertical1080p60 => "Vertical 1080×1920p60",
        }
    }

    /// The parameters this preset stamps; None for Custom (the dialogue's
    /// own fields apply).
    pub fn params(self) -> Option<PresetParams> {
        use lumit_media::encode::VideoCodec;
        match self {
            ExportPreset::Custom => None,
            ExportPreset::Youtube1080p60 => Some(PresetParams {
                size: (1920, 1080),
                codec: VideoCodec::H264,
                target_bps: 16_000_000,
                peak_bps: 24_000_000,
            }),
            // HEVC (H.264 fallback), VBR 25 target / 35 peak — YouTube's
            // 1440p60 band (docs/06 §7.5).
            ExportPreset::Youtube1440p60 => Some(PresetParams {
                size: (2560, 1440),
                codec: VideoCodec::Hevc,
                target_bps: 25_000_000,
                peak_bps: 35_000_000,
            }),
            // HEVC (the ladder falls back to x265 when no hardware offers
            // it), VBR 45 target / 60 peak — YouTube's 2160p60 band.
            ExportPreset::Youtube4k60 => Some(PresetParams {
                size: (3840, 2160),
                codec: VideoCodec::Hevc,
                target_bps: 45_000_000,
                peak_bps: 60_000_000,
            }),
            ExportPreset::Vertical1080p60 => Some(PresetParams {
                size: (1080, 1920),
                codec: VideoCodec::H264,
                target_bps: 16_000_000,
                peak_bps: 24_000_000,
            }),
        }
    }

    pub fn default_file_name(self) -> &'static str {
        match self {
            ExportPreset::Custom => "export.mp4",
            ExportPreset::Youtube1080p60 => "youtube-1080p60.mp4",
            ExportPreset::Youtube1440p60 => "youtube-1440p60.mp4",
            ExportPreset::Youtube4k60 => "youtube-4k60.mp4",
            ExportPreset::Vertical1080p60 => "vertical-1080x1920.mp4",
        }
    }
}

impl Crop {
    pub const NONE: Crop = Crop {
        top: 0,
        left: 0,
        bottom: 0,
        right: 0,
    };

    pub fn is_none(self) -> bool {
        self == Crop::NONE
    }

    /// The size a `w`×`h` frame becomes. Insets that meet or cross are
    /// clamped so at least one pixel survives — a crop that asked for nothing
    /// is a slip of the fingers, not a reason to fail an export.
    pub fn output_size(self, w: u32, h: u32) -> (u32, u32) {
        let out_w = w
            .saturating_sub(self.left.saturating_add(self.right))
            .max(1);
        let out_h = h
            .saturating_sub(self.top.saturating_add(self.bottom))
            .max(1);
        (out_w.min(w.max(1)), out_h.min(h.max(1)))
    }

    /// The window this crop keeps, as `(x, y, width, height)` in source
    /// pixels — clamped to the frame the same way [`Self::output_size`] is, so
    /// the two can never disagree about which pixels are copied.
    pub fn window(self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let (out_w, out_h) = self.output_size(w, h);
        let x = self.left.min(w.saturating_sub(out_w));
        let y = self.top.min(h.saturating_sub(out_h));
        (x, y, out_w, out_h)
    }

    pub fn filling(self, (w, h): (u32, u32), (to_w, to_h): (u32, u32)) -> Crop {
        let (x, y, kept_w, kept_h) = self.window(w, h);
        let shaped = |of: u32, by: u32, over: u32| {
            (f64::from(of) * f64::from(by) / f64::from(over.max(1))).round() as u32
        };
        let wide = shaped(kept_h, to_w, to_h).clamp(1, kept_w);
        let high = shaped(kept_w, to_h, to_w).clamp(1, kept_h);
        let left = x + (kept_w - wide) / 2;
        let top = y + (kept_h - high) / 2;
        Crop {
            top,
            left,
            bottom: h.saturating_sub(top + high),
            right: w.saturating_sub(left + wide),
        }
    }

    /// Copy the kept window out of a tightly-packed frame of `bytes_per_px`.
    /// A buffer too small for the frame it claims to be comes back unchanged,
    /// which is the calm answer: no panic, and a caller bug shows as a
    /// full-size frame rather than a crash mid-export.
    ///
    /// `per_px` counts *elements* of `T` in a pixel — four bytes for an
    /// eight-bit frame, four codes for a sixteen-bit one — so one row copy
    /// serves both depths.
    pub fn apply<T: Copy>(self, frame: Vec<T>, w: u32, h: u32, per_px: usize) -> Vec<T> {
        let (x, y, out_w, out_h) = self.window(w, h);
        let src_row = (w as usize).saturating_mul(per_px);
        // Nothing to crop, an empty frame, or a buffer smaller than the frame
        // it claims to be: hand it back whole. No panics in engine crates
        // (docs/14 §4), and a caller bug must show as a full-size frame rather
        // than a crash halfway through an export.
        if self.is_none() || w == 0 || h == 0 || frame.len() < src_row.saturating_mul(h as usize) {
            return frame;
        }
        let dst_row = (out_w as usize) * per_px;
        let skip = (x as usize) * per_px;
        let mut out = Vec::with_capacity(dst_row * out_h as usize);
        for row in 0..out_h as usize {
            let start = (y as usize + row) * src_row + skip;
            out.extend_from_slice(&frame[start..start + dst_row]);
        }
        out
    }

    /// The crop equivalent to the Viewer's region of interest — the rectangle
    /// the user swept on the picture, which crosses every boundary as
    /// fractions `[x0, y0, x1, y1]` rather than pixels (which pixel a
    /// point is depends on the raster, and the raster changes with the preview
    /// resolution).
    ///
    /// Degenerate input answers no crop, exactly as a degenerate region clears
    /// the region: a drag that ended where it began is a gesture, not an
    /// error.
    pub fn from_region(region: [f64; 4], w: u32, h: u32) -> Crop {
        let [x0, y0, x1, y1] = region;
        if !region.iter().all(|v| v.is_finite()) || x1 <= x0 || y1 <= y0 {
            return Crop::NONE;
        }
        let px = |v: f64, size: u32| (v.clamp(0.0, 1.0) * f64::from(size)).round() as u32;
        let (l, t, r, b) = (px(x0, w), px(y0, h), px(x1, w), px(y1, h));
        Crop {
            top: t,
            left: l,
            bottom: h.saturating_sub(b),
            right: w.saturating_sub(r),
        }
    }
}

fn has_guide_layer(doc: &Document) -> bool {
    doc.items.iter().any(|item| {
        matches!(item, ProjectItem::Composition(c) if c.layers.iter().any(|l| l.switches.guide))
    })
}

pub(super) fn apply_overrides(doc: &Arc<Document>, opts: &RenderOptions) -> Option<Arc<Document>> {
    // Guide layers leave the delivery the same way: not by a second
    // flag threaded through every walk, but by leaving this snapshot — so the
    // draw builder, the decode planner, the occlusion cull and the frame key
    // all agree, at every depth, that the layer is not there. The Viewer never
    // takes this path, so it keeps drawing them.
    let drop_guides = !opts.render_guides && has_guide_layer(doc);
    // Proxies leave the delivery by the same route, and for the same
    // reason it worked for guide layers: the project's own master switch is one
    // field on the snapshot, so clearing it here makes the decode planner, the
    // frame key and every nested walk agree — at every depth, and without a
    // second flag threaded through any of them — that this export reads the
    // originals. The Viewer never takes this path and keeps its proxies.
    //
    // Guarded on a proxy actually being *switched on* somewhere, not merely on
    // the two flags differing: nearly every project has the master switch on
    // and no proxies at all, and every ordinary export would otherwise clone a
    // whole document to alter a field that changes nothing (`render_guides`
    // takes the same care, for the same reason).
    let set_proxies =
        doc.use_proxies != opts.use_proxies && doc.proxies.values().any(|p| p.enabled);
    if !opts.changes_document() && !drop_guides && !set_proxies {
        return None;
    }
    let mut copy = Document::clone(doc);
    copy.use_proxies = opts.use_proxies;
    for item in &mut copy.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let comp = Arc::make_mut(comp);
        // The master switch is a comp setting, so it is set here rather than in
        // the layer loop — and in *every* comp, nested ones included, because
        // "on for checked layers" that stopped at the top comp would leave a
        // precomp's checked layers unblurred inside a blurred export.
        match opts.motion_blur {
            MotionBlurOverride::CompSetting => {}
            MotionBlurOverride::OnForChecked => comp.motion_blur.enabled = true,
            MotionBlurOverride::OffForAll => comp.motion_blur.enabled = false,
        }
        for layer in &mut comp.layers {
            if drop_guides && layer.switches.guide {
                // Reference-only means the whole layer: no picture, no sound,
                // and no solo — guide-ness governs the file, solo governs
                // which layers are looked at, so a soloed guide layer is still
                // absent and the solos it left behind still stand.
                layer.switches.visible = false;
                layer.switches.audible = false;
                layer.switches.solo = false;
                continue;
            }
            if !opts.effects {
                layer.switches.fx = false;
            }
            if !opts.honour_solo {
                layer.switches.solo = false;
            }
            if opts.motion_blur == MotionBlurOverride::OffForAll {
                layer.switches.motion_blur = false;
            }
            if opts.retime_blend == RetimeBlendOverride::OffForAll {
                layer.interpolation = Interpolation::Nearest;
                // A Sequence layer's clips carry their own policy beside the
                // layer's (docs/04 §10), and the decode planner reads the
                // clip's when there is one — so a row left alone here would
                // keep blending inside a sequence.
                if let LayerKind::Sequence { clips } = &mut layer.kind {
                    for clip in clips {
                        clip.interpolation = Interpolation::Nearest;
                    }
                }
            }
        }
    }
    Some(Arc::new(copy))
}

impl Default for ExportSpec {
    /// A comp-sized H.264 mp4 with sound — what a plain "Export…" has always
    /// meant — at every setting's own default.
    fn default() -> Self {
        Self {
            format: ExportFormat::Video(lumit_media::encode::VideoCodec::H264),
            target: None,
            bitrate: Bitrate::default(),
            rate_control: RateControl::default(),
            fps: None,
            range: None,
            include_audio: true,
            audio_bit_rate: PRESET_AUDIO_BPS,
            audio_rate: EXPORT_AUDIO_RATE,
            audio_depth: AudioDepth::default(),
            audio_layout: AudioLayout::default(),
            depth: BitDepth::default(),
            channels: Channels::default(),
            alpha: AlphaMode::Straight,
            colour_space: ColourSpace::default(),
            resample: lumit_core::pixels::Resample::default(),
            crop: Crop::NONE,
            fill: false,
            metadata: lumit_media::encode::Metadata::new(),
            render: RenderOptions::default(),
            when_done: WhenDone::default(),
            gif: lumit_media::encode::gif::GifOptions::default(),
            captions: captions::CaptionsOut::default(),
            loudness: None,
            stems: false,
            also: Vec::new(),
        }
    }
}

impl ExportSpec {
    /// Refuse a spec the chosen format cannot honour, before a single frame is
    /// rendered. A setting a format cannot carry is a mistake worth naming —
    /// silently ignoring it would deliver a file that is not what was asked
    /// for, and the user would find out from someone else.
    /// [`Self::check`], with the project's loaded colour config to hand.
    ///
    /// This is the delivery half of the asymmetry. A preview whose config has
    /// gone missing degrades calmly to the built-in transform and still shows a
    /// picture; a delivery does not, because a wrong colour space in a file
    /// somebody hands over is worse than an export that did not run. So a name
    /// the config can honour passes here, and every other name refuses —
    /// including the same name a moment after the config moved.
    pub fn check_with_colour(&self, colour: &crate::colour::ColourState) -> Result<(), String> {
        if let Some(name) = self.colour_space.ocio_name() {
            if self.depth.is_float() {
                return Err(format!(
                    "{} is written scene-linear and cannot be written in \"{name}\"",
                    self.format.extension()
                ));
            }
            let usable = colour
                .loaded()
                .filter(|l| l.usable())
                .and_then(|l| l.artefact(&crate::colour::Edge::Output(name.to_string())))
                .is_some();
            if !usable {
                return Err(match colour.loaded().and_then(|l| l.problem.clone()) {
                    Some(why) => format!("the colour space \"{name}\" cannot be delivered: {why}"),
                    None => format!(
                        "the colour space \"{name}\" is not in this project's colour config"
                    ),
                });
            }
            // Everything else the plain check asks still applies, minus the
            // build-availability line it would refuse on.
            let mut without = self.clone();
            without.colour_space = ColourSpace::default();
            without.also.clear();
            without.check()?;
            return outputs::check(self);
        }
        self.check()
    }

    pub fn check(&self) -> Result<(), String> {
        let caps = self.format.caps();
        if caps.video && !caps.depths.contains(&self.depth) {
            return Err(format!(
                "{} cannot carry {} colour",
                self.format.extension(),
                self.depth.label()
            ));
        }
        if self.channels == Channels::RgbAlpha && caps.video && !caps.alpha {
            return Err(format!(
                "{} cannot carry an alpha channel",
                self.format.extension()
            ));
        }
        if !self.colour_space.is_available() {
            return Err(format!(
                "the colour space \"{}\" is not available in this build",
                self.colour_space.label()
            ));
        }
        if caps.video && !caps.colour_spaces.contains(&self.colour_space) {
            return Err(format!(
                "{} cannot state that it is {}",
                self.format.extension(),
                self.colour_space.label()
            ));
        }
        if caps.audio && !caps.audio_rates.contains(&self.audio_rate) {
            return Err(format!(
                "{} cannot be written at {} Hz",
                self.format.extension(),
                self.audio_rate
            ));
        }
        if caps.audio && !caps.audio_depths.contains(&self.audio_depth) {
            return Err(format!(
                "{} cannot carry {}-bit sound",
                self.format.extension(),
                self.audio_depth.bits()
            ));
        }
        if !caps.video && !caps.audio && !matches!(self.format, ExportFormat::Captions(_)) {
            return Err("this format can carry neither picture nor sound".to_owned());
        }
        captions::check(self)?;
        outputs::check(self)
    }

    /// The render settings this export actually runs with.
    ///
    /// **A sound file has no picture, so it takes no picture settings.** Every
    /// field of [`RenderOptions`] is a statement about how the composition is
    /// *drawn* — the tier it draws at, whether the effect stacks run, which
    /// layers the picture looks at, which files it reads. An audio-only export
    /// draws nothing, so it runs at the defaults whatever the spec carries (the
    /// owner's ruling of 2026-08-30; the dialogue dims the whole Composition
    /// group for the same reason).
    ///
    /// It matters because two of them did reach the mix. `honour_solo: false`
    /// clears every layer's solo switch, and the mixer counts the solos of
    /// layers that make a sound, so a picture setting was deciding what a
    /// `.wav` contained. The defaults are the two rules that are *not* picture
    /// settings: solos are honoured, exactly as playback honours them,
    /// and a guide layer stays reference-only at every depth, its sound no more
    /// delivered than its picture.
    pub fn render_options(&self) -> RenderOptions {
        match self.format {
            ExportFormat::Audio(_) | ExportFormat::Stems(_) => RenderOptions::default(),
            _ => self.render,
        }
    }

    /// The video bitrate this spec runs with, as `(target, peak)` — the typed
    /// numbers, or the worked-out ones for `size` — and `None` for a format
    /// with no bitrate to choose. `size` is the frame actually being written,
    /// which is the composition's own whenever no target was named.
    pub fn resolved_bitrate(&self, size: (u32, u32), fps: f64) -> Option<(i64, Option<i64>)> {
        if !self.format.caps().bit_rate {
            return None;
        }
        let codec = match self.format {
            ExportFormat::Video(c) => c,
            // Audio-only: the AAC bitrate is its own field; there is no video
            // rate to work out.
            _ => return None,
        };
        Some(match self.bitrate {
            Bitrate::EncoderDefault => return None,
            Bitrate::Auto | Bitrate::MaxSize { .. } => {
                let (w, h) = self.target.unwrap_or(size);
                let (t, p) = auto_bitrate(w, h, fps, codec);
                (t, Some(p))
            }
            Bitrate::Manual {
                target_bps,
                peak_bps,
            } => (
                target_bps,
                peak_bps.or_else(|| Some((target_bps as f64 * PEAK_MULTIPLE).round() as i64)),
            ),
        })
    }
    pub fn fitted(&self, size: (u32, u32), fps: f64, frames: usize) -> Result<Self, String> {
        let Bitrate::MaxSize { bytes, aim } = self.bitrate else {
            return Ok(self.clone());
        };
        let seconds = frames.max(1) as f64 / fps.max(1.0);
        let packets = fps + f64::from(self.audio_rate) / AAC_FRAME;
        let room = aim as f64 * 8.0 * FOR_THE_PICTURE / seconds - packets * PACKET_BITS;
        let mut spec = self.clone();
        spec.rate_control = RateControl::Vbr;
        let sound = super::format::sound_rate(self);
        let sound = if spec.format.caps().audio_depths.len() == 1 && sound > 0.0 {
            let rate = sound.min((room / 2.0).max(LEAST_SOUND));
            spec.audio_bit_rate = rate as i64;
            rate
        } else {
            sound
        };
        if room - sound < LEAST_PICTURE {
            return Err(too_small(bytes));
        }
        let most = spec.resolved_bitrate(size, fps).map(|(auto, _)| auto * 4);
        let rate = (room - sound) as i64;
        spec.bitrate = Bitrate::Manual {
            target_bps: most.map_or(rate, |most| rate.min(most)),
            peak_bps: None,
        };
        Ok(spec)
    }
}

const AAC_FRAME: f64 = 1024.0;
const PACKET_BITS: f64 = 128.0;
const FOR_THE_PICTURE: f64 = 0.97;
const LEAST_PICTURE: f64 = 50_000.0;
const LEAST_SOUND: f64 = 32_000.0;

pub(super) fn too_small(bytes: u64) -> String {
    let size = format!("{:.1}", bytes as f64 / 1e6);
    format!("Could not fit in {} MB", size.trim_end_matches(".0"))
}
