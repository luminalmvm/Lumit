use super::*;

impl HeadlessRenderer {
    /// Build a headless renderer, acquiring a GPU adapter and compiling the
    /// shader engines. `Err` when no adapter exists (the bridge turns this into
    /// its "no adapter" state) or the device request fails.
    pub fn new() -> Result<Self, String> {
        #[cfg(windows)]
        let _opening = lumit_gpu::device::opening();
        let gpu = lumit_gpu::GpuContext::headless().map_err(|e| e.to_string())?;
        let colour = lumit_gpu::ColourEngine::new(&gpu);
        let compositor = lumit_gpu::composite::Compositor::new(&gpu);
        let fx = lumit_gpu::fx::FxEngine::new(&gpu);
        let scope = lumit_gpu::scope::ScopeEngine::new(&gpu);
        Ok(Self::from_engines(gpu, colour, compositor, fx, scope))
    }

    /// A renderer around the device and engines another one has finished
    /// with ([`Self::into_engines`]). Its caches, probes and decoders are new,
    /// so nothing of the last project comes with them.
    #[must_use]
    pub fn reusing(shared: lumit_gpu::SharedGpu) -> Self {
        shared.reset();
        let lumit_gpu::SharedGpu {
            ctx,
            colour,
            compositor,
            fx,
            scope,
        } = shared;
        Self::from_engines(ctx, colour, compositor, fx, scope)
    }

    /// The device and engines back out of a renderer, for the next one.
    #[must_use]
    pub fn into_engines(self) -> Option<lumit_gpu::SharedGpu> {
        let Self {
            gpu, parts, scope, ..
        } = self;
        let mut parts = parts?;
        let fx = parts.fx.remove(&lumit_gpu::WORKING_FORMAT)?;
        parts.fx.clear();
        let mut fx = Arc::into_inner(fx)?;
        fx.drop_project_textures();
        parts.compositor.drop_attachment();
        parts.colour.drop_pack_room();
        Some(lumit_gpu::SharedGpu {
            ctx: gpu,
            colour: parts.colour,
            compositor: parts.compositor,
            fx,
            scope,
        })
    }

    pub(super) fn from_engines(
        gpu: lumit_gpu::GpuContext,
        colour: lumit_gpu::ColourEngine,
        compositor: lumit_gpu::composite::Compositor,
        fx: lumit_gpu::fx::FxEngine,
        scope: lumit_gpu::scope::ScopeEngine,
    ) -> Self {
        lumit_core::largest_picture::set_card(gpu.device.limits().max_texture_dimension_2d);
        // The intermediate store holds frame-sized textures across frames, so
        // it is registered with the governor rather than spending the card
        // behind its back (docs/13 §3). Every other cache on this renderer is
        // host memory; this one is the card's.
        let mut fx_cache = crate::fxops::FxCache::default();
        fx_cache.account_against(std::sync::Arc::clone(gpu.ledger()));
        let parts = Parts {
            colour,
            compositor,
            fx: std::collections::HashMap::from([(gpu.working(), Arc::new(fx))]),
            lut_cache: std::cell::RefCell::new(crate::fxops::LutCache::default()),
            fx_cache: std::cell::RefCell::new(fx_cache),
            flow: std::cell::RefCell::new(crate::realise::CompositeFlow::default()),
        };
        // Flow runs on this same device rather than opening one of its own.
        // The handles are reference-counted, so this shares it.
        let pool = DecodePool::with_gpu(&gpu);
        // One ledger for the whole renderer, taken before the device moves into
        // the struct: every store below that holds frame-sized memory registers
        // against this one account (docs/13 §3).
        let ledger = std::sync::Arc::clone(gpu.ledger());
        crate::model::account_against(&ledger);
        crate::voice::account_against(&ledger);
        Self {
            gpu,
            parts: Some(parts),
            scope,
            probes: RefCell::default(),
            probe_ahead: None,
            stills_ahead: RefCell::default(),
            pool,
            retained: None,
            frame_textures: {
                let mut lru = lumit_cache::ByteLru::new(DEFAULT_VRAM_CACHE_BYTES);
                // Evictions have to be visible, or the tiers below never hear
                // that a frame exists and the ladder is a drop (docs/06 §5.3).
                lru.collect_evictions();
                // Finished frames held on the card, kept across frames like the
                // intermediates and counted in the same account (docs/13 §3).
                lru.account_against(ledger, lumit_budget::Tier::Vram);
                lru
            },
            demotions: Vec::new(),
            demotion_copies: demotions::Copies::default(),
            demotions_failed: 0,
            demotions_dropped: 0,
            upload_pool: Vec::new(),
            frame_texture_version: 0,
            frame_texture_hits: 0,
            reach_seen: None,
            reach_by_frame: HashMap::new(),
            cut_frames: std::collections::HashSet::new(),
            warm: None,
            progress: None,
            profile: None,
            watching: false,
            measuring: false,
            view: lumit_gpu::DisplayParams::NEUTRAL,
            colour: crate::colour::ColourState::default(),
            colour_view: None,
            colour_output: None,
            transparent_background: false,
            ground: None,
            spare_readback: None,
            region: None,
            #[cfg(all(windows, feature = "shared-texture"))]
            shared: Vec::new(),
            #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
            shared_dmabuf: Vec::new(),
            #[cfg(all(target_os = "macos", feature = "shared-texture-macos"))]
            shared_iosurface: Vec::new(),
        }
    }

    pub fn set_progress_sink(&mut self, sink: Option<crate::profile::ProgressSink>) {
        self.progress = sink;
    }

    pub fn set_profile_sink(&mut self, sink: Option<crate::profile::ProfileSink>) {
        self.profile = sink;
    }

    /// Should the frames from here on report their progress? Off during
    /// playback, on for a scrub or a value drag — the renderer cannot tell
    /// which it is being driven for, so the driver says.
    pub fn watch_frames(&mut self, watching: bool) {
        self.watching = watching;
    }

    /// Should the frames from here on be measured? This one is not free: a
    /// measured frame fences the graphics card at every node (see
    /// `crate::profile`), so it is on only while something is showing the
    /// numbers, and never during playback.
    pub fn measure_frames(&mut self, measuring: bool) {
        self.measuring = measuring;
    }

    /// Whether the renders from here on may add to the per-effect cache. On
    /// for a committed document's scrub and edit renders; off for a drag's
    /// provisional values and for playback, which would only churn the budget.
    /// Lookups happen either way. Never in the browser build, where an output
    /// could hold a footage stand-in.
    pub fn keep_effect_outputs(&mut self, keep: bool) {
        let keep = keep && cfg!(not(target_arch = "wasm32"));
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().keep_outputs(keep);
        }
    }

    pub fn set_effect_cache_budget(&mut self, bytes: usize) {
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().set_budget(bytes);
        }
    }

    /// `(used_bytes, budget_bytes, entries)` of the per-effect cache, and
    /// `(kernels run, ops served held)` since the renderer was made.
    #[must_use]
    pub fn effect_cache_stats(&self) -> ((usize, usize, usize), (u64, u64)) {
        self.parts.as_ref().map_or(((0, 0, 0), (0, 0)), |parts| {
            let c = parts.fx_cache.borrow();
            (c.stats(), c.counts())
        })
    }

    /// `(nested frames realised, nested frames served held)` since the
    /// renderer was made.
    #[must_use]
    pub fn nested_frame_counts(&self) -> (u64, u64) {
        self.parts
            .as_ref()
            .map_or((0, 0), |parts| parts.fx_cache.borrow().nested_counts())
    }

    /// Whether the frames from here on are being measured **and** there is
    /// somewhere for the numbers to go.
    ///
    /// The caller that owns the tiers above this renderer asks, because only a
    /// *composited* frame yields numbers: a frame served from a cache costs
    /// nothing and therefore reveals nothing. The cache is still allowed to
    /// answer a measured request — the caller notes that it did, and
    /// composites the frame again for its numbers when the editor is idle.
    #[must_use]
    pub fn measuring(&self) -> bool {
        self.measuring && self.profile.is_some()
    }

    /// The recorder for one frame, or `None` when this frame is neither
    /// watched nor measured — in which case the render walks exactly as it did
    /// before the profiler existed.
    pub(super) fn profiler_for(
        &self,
        comp: Uuid,
        frame: u64,
    ) -> Option<crate::profile::FrameProfiler> {
        let watching = self.watching && self.progress.is_some();
        let measuring = self.measuring && self.profile.is_some();
        (watching || measuring).then(|| {
            crate::profile::FrameProfiler::new(
                comp,
                frame,
                watching.then(|| self.progress.clone()).flatten(),
                measuring,
            )
        })
    }

    /// Set the Viewer's exposure and tone map for every frame this renderer
    /// composites from here on. Preview only — see [`Self::view`].
    ///
    /// A non-neutral view **names its frames differently** rather than leaving
    /// them nameless: the look is baked into the display-encoded pixels these
    /// tiers hold, so a frame under one is a different picture and takes a
    /// different name. Refusing a name instead switched every tier off for as
    /// long as a control was engaged, which is a whole session for anyone who
    /// works with the tone map on. Neutral is unchanged and keeps the names it
    /// always had, so frames banked before this still come back. An export is
    /// always neutral, so a graded preview frame can never be served as one.
    pub fn set_display_view(&mut self, view: lumit_gpu::DisplayParams) {
        self.view = view;
    }

    /// Show the picture through one of the loaded config's display/view pairs,
    /// or through the built-in transform (`None`).
    ///
    /// A way of looking, like the display view above, and folded into the
    /// frame's name for the same reason: two views are two different pictures,
    /// and a frame banked under one must never be served as the other. The
    /// linear tiers upstream are untouched, which is most of the point of
    /// caching linear (docs/impl/ocio.md §5.5).
    pub fn set_colour_view(&mut self, view: Option<(String, String)>) {
        self.colour_view = view;
    }

    #[must_use]
    pub fn colour_view(&self) -> Option<&(String, String)> {
        self.colour_view.as_ref()
    }

    /// Deliver into one of the config's colour spaces. The export path sets
    /// this; nothing else does.
    pub fn set_colour_output(&mut self, space: Option<String>) {
        self.colour_output = space;
    }

    /// Whether a named colour space can actually be delivered right now — the
    /// question the export's refusal asks, and the one half of the asymmetry
    /// that says no. A preview degrades; a delivery does not.
    #[must_use]
    pub fn can_deliver_colour_space(&self, name: &str) -> bool {
        self.colour
            .loaded()
            .filter(|l| l.usable())
            .and_then(|l| l.artefact(&crate::colour::Edge::Output(name.to_string())))
            .is_some()
    }

    /// Let a Custom shader that will not compile keep drawing with the last
    /// pipeline that did (custom-shader.md §3.2).
    ///
    /// **Off unless an interactive surface turns it on**, which is why it is a
    /// call rather than a default: editing a shader means being syntactically
    /// broken most of the time, and a Viewer that went black on every keystroke
    /// would be unusable — but a frame drawn that way is a picture with a badge
    /// over it, not a fact about the project, so it is shown and discarded. An
    /// export renderer is a renderer of its own on a device of its own, and
    /// never calls this: it renders a broken shader as identity and puts the
    /// error in the log, because an export that silently used yesterday's shader
    /// would be worse than one that says the shader is broken.
    pub fn allow_stale_shaders(&self, on: bool) {
        if let Some(parts) = self.parts.as_ref() {
            for fx in parts.fx_all() {
                fx.allow_stale_shaders(on);
            }
        }
    }

    #[must_use]
    pub fn colour(&self) -> &crate::colour::ColourState {
        &self.colour
    }

    /// Bring the colour state into line with the document. Called at the top of
    /// every render, so a config swapped, moved or edited on disk is picked up
    /// without anyone having to remember to say so.
    pub fn sync_colour(&mut self, doc: &lumit_core::model::Document) {
        self.colour.sync(doc);
    }

    /// The tables the display pass binds: the export's output space if one was
    /// named, else the Viewer's chosen view, else nothing at all.
    ///
    /// Both come out of the same bake and bind to the same dispatch, so preview
    /// and export match **by construction** rather than by two paths agreeing.
    pub(super) fn display_tables(&self) -> Option<lumit_gpu::OcioTables> {
        let loaded = self.colour.loaded().filter(|l| l.usable())?;
        let edge = match (&self.colour_output, &self.colour_view) {
            (Some(space), _) => crate::colour::Edge::Output(space.clone()),
            (None, Some((display, view))) => {
                crate::colour::Edge::DisplayView(display.clone(), view.clone())
            }
            // The built-in view. Under a config-defined working space the
            // pixels are not Rec.709, so the built-in sRGB encode is baked
            // with the primaries change in front of it; under Lumit's own
            // working space the hardware encode is the pass this always was.
            (None, None) => {
                loaded.rec709_to_working()?;
                crate::colour::Edge::BuiltinDisplay
            }
        };
        let artefact = loaded.artefact(&edge)?;
        Some(crate::colour::tables(&artefact))
    }

    pub(crate) fn shows_through_a_config(&self) -> bool {
        self.display_tables().is_some()
    }

    /// Leave the fronted comp's background colour out of the composite, so
    /// pixels nothing covers stay transparent and the Viewer's transparency
    /// grid shows through them. An export asks for it where its file
    /// carries alpha, and draws the backdrop where it does not.
    ///
    /// The flag is folded into the frame's name (see [`Self::named_under_view`]):
    /// the two backdrops are two different pictures, and a frame banked under
    /// one must never be served as the other.
    pub fn set_transparent_background(&mut self, transparent: bool) {
        self.transparent_background = transparent;
    }

    /// Draw a 3D viewport's ground into the frame, or no ground with `None`.
    /// Folded into the frame's name like the backdrop, so a frame with the
    /// floor is never served without it.
    pub fn set_ground(&mut self, ground: Option<crate::realise::ViewGround>) {
        self.ground = ground.filter(|g| {
            g.colour.iter().all(|v| v.is_finite())
                && [g.middle, g.floor, g.step].iter().all(|v| v.is_finite())
                && g.step > 0.0
        });
    }

    /// Composite only a sub-rectangle of the fronted comp — the Viewer's
    /// **region of interest** (docs/07 §2.2). Given as fractions of the
    /// comp (`[u0, v0, u1, v1]`, top-left to bottom-right) so the caller never
    /// has to know which raster the engine will settle on; `None` clears it.
    ///
    /// A way of looking, like the two above: the export renderer is never sent
    /// one, which is what keeps a region from ever reaching a file. The flag is
    /// folded into the frame's name — a cropped frame is not the full frame,
    /// and serving one for the other would put a corner of the picture on
    /// screen as though it were all of it.
    ///
    /// Degenerate input (inverted, empty, out of range, not finite) clears the
    /// region rather than faulting: a drag that ends where it began is a
    /// gesture, not an error.
    pub fn set_region(&mut self, region: Option<[f32; 4]>) {
        self.region = region.filter(|r| {
            r.iter().all(|v| v.is_finite())
                && r[0] >= 0.0
                && r[1] >= 0.0
                && r[2] <= 1.0
                && r[3] <= 1.0
                && r[2] - r[0] > 1e-3
                && r[3] - r[1] > 1e-3
                // A region covering the whole comp is no region at all, and
                // saying so keeps its frames sharing the full frame's names.
                && (r[0] > 0.0 || r[1] > 0.0 || r[2] < 1.0 || r[3] < 1.0)
        });
    }

    /// The region of interest, as fractions of the comp; `None` is the whole
    /// frame.
    #[must_use]
    pub fn region(&self) -> Option<[f32; 4]> {
        self.region
    }

    /// The region in comp pixels for a `w`×`h` composition, rounded out to
    /// whole pixels so the window never lands on a fraction of one.
    pub(super) fn region_px(&self, w: u32, h: u32) -> Option<lumit_gpu::composite::Region> {
        let r = self.region?;
        let (fw, fh) = (w as f32, h as f32);
        let x = (r[0] * fw).floor().clamp(0.0, fw - 1.0);
        let y = (r[1] * fh).floor().clamp(0.0, fh - 1.0);
        let rw = (r[2] * fw).ceil().clamp(1.0, fw) - x;
        let rh = (r[3] * fh).ceil().clamp(1.0, fh) - y;
        (rw >= 1.0 && rh >= 1.0).then_some(lumit_gpu::composite::Region { x, y, w: rw, h: rh })
    }

    /// A content name with the Viewer's own way of looking folded in.
    ///
    /// Neutral returns the name untouched — byte-for-byte what
    /// [`crate::cache::frame_key`] gave — so nothing already banked is
    /// orphaned, on disk least of all. Anything else mixes the look in through
    /// the same hash the name was built with, under its own tag so a look can
    /// never be confused for content.
    pub fn named_under_view(&self, base: u128) -> u128 {
        #[cfg(windows)]
        let base = if self
            .gpu
            .device
            .features()
            .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_WIN32)
        {
            crate::cache::folded(b"windows-vulkan/", base, &[])
        } else {
            base
        };
        let colour_id = self.colour.frame_identity();
        if self.view.is_neutral()
            && !self.transparent_background
            && self.ground.is_none()
            && self.region.is_none()
            && colour_id == 0
            && self.colour_view.is_none()
            && self.colour_output.is_none()
        {
            return crate::model::named_as_shown(base);
        }
        let mut h = blake3::Hasher::new();
        h.update(b"view/");
        h.update(&base.to_le_bytes());
        // The colour config, and which of its views the picture is shown
        // through (docs/impl/ocio.md §5.5). The config's own content hash, so
        // editing it on disk retires every frame it made; the view names, so
        // switching view re-encodes and switching back finds the old frames
        // still banked.
        h.update(&colour_id.to_le_bytes());
        if let Some((display, view)) = &self.colour_view {
            h.update(b"dv/");
            h.update(display.as_bytes());
            h.update(b"/");
            h.update(view.as_bytes());
        }
        if let Some(space) = &self.colour_output {
            h.update(b"out/");
            h.update(space.as_bytes());
        }
        h.update(&self.view.gain.to_bits().to_le_bytes());
        h.update(&[
            u8::from(self.view.tone_map),
            u8::from(self.transparent_background),
        ]);
        // The region. A cropped frame is a different picture of a
        // different size, so it takes a different name — which is exactly what
        // lets scrubbing inside a region use the cache at all, rather than
        // refusing to name frames while one is set.
        if let Some(r) = self.region {
            h.update(b"roi/");
            for v in r {
                h.update(&v.to_bits().to_le_bytes());
            }
        }
        if let Some(g) = self.ground {
            h.update(b"ground/");
            let [r, gr, b, a] = g.colour;
            for v in [r, gr, b, a, g.middle, g.floor, g.step] {
                h.update(&v.to_bits().to_le_bytes());
            }
        }
        let bytes = h.finalize();
        let mut k = [0u8; 16];
        k.copy_from_slice(&bytes.as_bytes()[..16]);
        crate::model::named_as_shown(u128::from_le_bytes(k))
    }

    #[must_use]
    pub fn display_view(&self) -> lumit_gpu::DisplayParams {
        self.view
    }

    /// Let this renderer make a Lens flare's bake, and read a 3D model, beside
    /// the frame rather than inside it, so neither stops the picture.
    ///
    /// **Off by default, and the exporter never turns it on.** An export builds
    /// its own renderer on its own device, so it starts with an empty bake
    /// cache and bakes inside the frame exactly as it always did — which is
    /// what keeps the preview-equals-export identity true and an export
    /// bit-for-bit what it was. The Viewer's renderer turns it on.
    ///
    /// A frame drawn with the previous lens must not be filed under a name
    /// that says it was drawn with this one, so such a frame is made and not
    /// kept — see [`Self::flare_substitutions`], which says exactly which
    /// frames those were.
    pub fn set_deferred_flare_bakes(&self, deferred: bool) {
        crate::model::read_aside(deferred);
        if let Some(parts) = self.parts.as_ref() {
            for fx in parts.fx_all() {
                fx.set_deferred_flare_bakes(deferred);
            }
        }
    }

    /// A number that moves whenever a flare bake is queued or lands, or a frame
    /// the browser build's page decoded lands. Read either side of a render to
    /// answer "did this frame draw the lens its parameters name?", and on an
    /// idle tick to notice that the picture is now worth making again.
    #[must_use]
    pub fn flare_bake_generation(&self) -> u64 {
        self.parts.as_ref().map_or(0, |parts| {
            parts
                .fx_all()
                .map(lumit_gpu::fx::FxEngine::flare_bake_generation)
                .sum::<u64>()
        }) + crate::model::reads()
            + lumit_media::frames_landed()
    }

    /// How many times a frame has drawn a lens flare with other optics than
    /// its parameters name, or footage the browser build's page is still
    /// decoding, or a read-back there from an earlier frame. Read either side
    /// of a render: unmoved means it may be banked.
    #[must_use]
    pub fn flare_substitutions(&self) -> u64 {
        self.parts.as_ref().map_or(0, |parts| {
            parts
                .fx_all()
                .map(lumit_gpu::fx::FxEngine::flare_substitutions)
                .sum::<u64>()
        }) + crate::model::left_out()
            + lumit_media::stand_ins()
            + lumit_gpu::device::read_stand_ins()
            + crate::gpufx::ofx::missed()
            + crate::decode::model_turns()
    }

    #[must_use]
    pub fn flare_bake_pending(&self) -> bool {
        self.parts.as_ref().is_some_and(|parts| {
            parts
                .fx_all()
                .any(lumit_gpu::fx::FxEngine::flare_bake_pending)
        }) || crate::model::reading()
    }
}
