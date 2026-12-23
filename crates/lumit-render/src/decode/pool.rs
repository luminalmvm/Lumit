use super::*;

impl OpenDecoders {
    #[must_use]
    pub fn len(&self) -> usize {
        self.open.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Close `item`'s decoder, if one is open: its file has changed, so the
    /// next decode opens the new one.
    pub fn close(&mut self, item: Uuid) {
        self.live_stills.remove(&item);
        self.open.remove(&item);
    }

    /// The decodes that follow are for another frame, the unit "used lately"
    /// counts in. A decoder the last frame did not use lets go of its RGBA frame.
    pub fn next_frame(&mut self) {
        self.frame += 1;
        self.live_stills.retain(|_, s| s.rgba.strong_count() != 0);
        let idle = self.open.values_mut().filter(|o| o.0 + 1 < self.frame);
        idle.for_each(|(_, dec)| dec.let_go_of_rgba());
    }

    pub fn open(
        &mut self,
        item: Uuid,
        source: &lumit_media::sequence::MediaSource,
    ) -> Result<&mut lumit_media::decode::VideoDecoder, lumit_media::MediaError> {
        on_card::before_open(self, item);
        let frame = self.frame;
        let slot = match self.open.entry(item) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                // The sidecar cache first: the index the probe wrote is the
                // index this decoder opens with, so the first frame costs a
                // read rather than a fresh packet scan of the file.
                let index = crate::media_index::load_or_build_index(source)?;
                e.insert((frame, on_card::open(&self.target, source, index)?))
            }
        };
        slot.0 = frame;
        Ok(&mut slot.1)
    }

    /// One read-ahead decode, as the render's own decode would make it. `None`
    /// when the file will not open or the frame will not decode: the render
    /// tries it inline and reports the error through the path that knows how.
    pub fn decode_want(
        &mut self,
        want: &crate::headless::PrefetchWant,
    ) -> Option<lumit_media::decode::DecodedFrame> {
        let dec = self.open(want.item, &want.source).ok()?;
        let frame = want.frame.min(dec.frame_count().saturating_sub(1));
        dec.frame_rgba(frame, want.target_width).ok()
    }
}

impl Default for DecodePool {
    fn default() -> Self {
        Self::new()
    }
}

impl DecodePool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            decoders: OpenDecoders::default(),
            sources: HashMap::new(),
            frame_cache: lumit_cache::ByteLru::new(DEFAULT_DECODE_CACHE_BYTES),
            #[cfg(not(target_arch = "wasm32"))]
            planes: lumit_cache::ByteLru::new(DEFAULT_DECODE_CACHE_BYTES),
            #[cfg(not(target_arch = "wasm32"))]
            budget: DEFAULT_DECODE_CACHE_BYTES,
            flow_engine: flow_engine::Lazy::default(),
            synthesis: None,
            refuse_substitution: false,
            hand_over: false,
            coming: None,
            gpu: None,
            flow_cache: flow_store::FlowCache::new(DEFAULT_FLOW_CACHE_BYTES),
            comp_decodes: 0,
            ledger: None,
        }
    }

    /// A pool that runs flow on the renderer's device rather than one of its
    /// own. The handles are reference-counted clones, so this shares
    /// the device rather than duplicating it — flow work then queues behind the
    /// same driver as everything else instead of competing with it from a
    /// second context.
    ///
    /// The governor's ledger is shared with it for the same reason
    /// ([`lumit_gpu::GpuContext::sharing`]): flow fields are spending the same
    /// card as the frames they are measured from, and a second ledger would
    /// have both halves believing they had all of it.
    #[must_use]
    pub fn with_gpu(ctx: &lumit_gpu::GpuContext) -> Self {
        let mut pool = Self {
            gpu: Some(lumit_gpu::GpuContext::sharing(ctx)),
            ..Self::new()
        };
        pool.use_card(ctx);
        pool
    }

    /// Account both of this pool's stores against the governor's ledger
    /// (docs/13 §3), in the **host memory** tier.
    ///
    /// Decoded frames and measured flow fields are the largest things this
    /// process holds in ordinary memory — three quarters of a gigabyte of
    /// default budget between them — and until now each knew only its own
    /// ceiling. Two private budgets that cannot see each other, next to the
    /// card's, is how a machine ends up holding rather more than any one of
    /// them would have allowed.
    ///
    /// The pool's own flow work is on the card and is already counted there by
    /// the context it shares.
    pub fn account_against(&mut self, ledger: std::sync::Arc<lumit_budget::Ledger>) {
        self.frame_cache
            .account_against(std::sync::Arc::clone(&ledger), lumit_budget::Tier::Ram);
        #[cfg(not(target_arch = "wasm32"))]
        self.planes
            .account_against(std::sync::Arc::clone(&ledger), lumit_budget::Tier::Ram);
        self.flow_cache
            .account_against(&ledger, lumit_budget::Tier::Ram);
        self.decoders.target.ledger = Some(Arc::clone(&ledger));
        self.ledger = Some(ledger);
    }

    /// **The second rung of the ladder** (docs/13 §4) for host memory: when the
    /// governor says memory is spent, give back the cold half of both stores.
    ///
    /// They are the cheapest thing in the process to lose — a cache entry is a
    /// decode that need not happen again, never a picture that cannot be made —
    /// and losing one is invisible in the output, which is what makes this a
    /// step that may be taken on a memory reading at all. Answers whether
    /// anything actually went.
    pub fn trim_under_pressure(&mut self) -> bool {
        if !self.ram_pressure().should_trim() {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let planes = self.planes.evict_cold_half();
        #[cfg(target_arch = "wasm32")]
        let planes = false;
        planes | self.frame_cache.evict_cold_half() | self.flow_cache.evict_cold_half()
    }

    #[must_use]
    pub fn ram_pressure(&self) -> lumit_budget::Pressure {
        self.frame_cache
            .pressure()
            .unwrap_or(lumit_budget::Pressure::Easy)
    }

    /// Fail rather than stand the built-in engine in when a layer's model
    /// engine will not paint. Set on the pool an export writes through, and on
    /// no other: the substitution is what keeps a shot lookable while a pack is
    /// missing, and the refusal is what keeps it out of a file (docs/08 §3.1).
    pub fn refuse_substitution(&mut self) {
        self.refuse_substitution = true;
    }

    /// Hand a frame decoded ahead to the last layer of its comp frame that
    /// reads it, out of the cache, rather than copying it. Set on the pool an
    /// export renders through, which asks for each frame once: at 4K the copy
    /// was a fifth of the time a frame took.
    pub fn hand_over_prefetched(&mut self) {
        self.hand_over = true;
    }

    /// Copy `item`'s `frame` at this width out of the cache rather than hand
    /// it over, as a later frame reads it too.
    pub fn keep(&mut self, item: Uuid, frame: usize, target_width: Option<u32>) {
        if let Some(held) = self
            .frame_cache
            .peek_mut(&(item, frame, target_width, None))
        {
            held.once = false;
        }
    }

    #[must_use]
    pub fn comp_decodes(&self) -> u64 {
        self.comp_decodes
    }

    /// What the decoded-frame cache is holding, and how many decoders are
    /// open — the pool's share of the memory report.
    ///
    /// The decoders are counted rather than measured: what a `VideoDecoder`
    /// holds is FFmpeg's business (and, with hardware decode, the driver's), so
    /// a number of them is honest where a number of bytes would be invented.
    #[must_use]
    pub fn memory(&self) -> (usize, usize) {
        #[cfg(not(target_arch = "wasm32"))]
        let planes = self.planes.used_bytes();
        #[cfg(target_arch = "wasm32")]
        let planes = 0;
        (self.frame_cache.used_bytes() + planes, self.decoders.len())
    }

    #[must_use]
    pub fn holds(&self, item: Uuid, frame: usize, target_width: Option<u32>) -> bool {
        self.frame_cache
            .contains_key(&(item, frame, target_width, None))
    }

    pub(crate) fn holds_still(&self, item: Uuid, target_width: Option<u32>) -> bool {
        self.holds(item, 0, target_width)
            || self
                .decoders
                .live_stills
                .get(&item)
                .is_some_and(|s| s.target_width == target_width && s.rgba.strong_count() != 0)
    }

    pub fn set_budget(&mut self, bytes: usize) {
        #[cfg(target_arch = "wasm32")]
        self.frame_cache.set_budget(bytes);
        #[cfg(not(target_arch = "wasm32"))]
        if self.budget != bytes {
            self.budget = bytes;
            self.share_out(false, 0);
        }
    }

    /// Drop every cached decoded frame, keeping the open decoders (Settings →
    /// Clear cache). There are few of them ([`MAX_OPEN_DECODERS`]) and each is
    /// expensive to open again.
    pub fn clear(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.forget_video();
            self.planes.clear();
        }
        self.flow_cache.clear();
        self.frame_cache.clear();
        self.decoders.live_stills.clear();
    }

    /// Note the file `item` is about to be decoded from, and how it is read.
    /// When either is not what it was before, the decoder open on the old one
    /// goes, and every decoded frame with it: they are filed by item and
    /// frame, so the old reading's would be handed back as the new one's.
    fn settle(&mut self, item: Uuid, source: &lumit_media::sequence::MediaSource, slate: bool) {
        if slate {
            return;
        }
        match self.sources.get(&item) {
            Some(known) if known == source => {}
            known => {
                if known.is_some() {
                    self.decoders.close(item);
                    self.clear();
                }
                self.sources.insert(item, source.clone());
            }
        }
    }

    pub(super) fn settle_job(&mut self, job: &CompJob) {
        self.settle(job.item, &job.source, job.slate);
        for cut in &job.cuts {
            match cut {
                Cut::Neighbour(_, clip)
                | Cut::Moment(_, Some(clip))
                | Cut::Under(_, Some(clip)) => self.settle_job(clip),
                Cut::Moment(_, None) | Cut::Under(_, None) => {}
            }
        }
    }

    pub fn decode_footage(&mut self, req: &Request) -> Result<FramePixels, String> {
        self.decoders.next_frame();
        self.settle(req.item, &req.source, req.slate.is_some());
        decode(&mut self.decoders, &mut self.frame_cache, req, false)
    }

    /// File a frame decoded elsewhere (the decode-ahead thread) into the
    /// decoded-frame cache, under the same key a decode here would use — the
    /// hand-off that makes a prefetched render decode nothing.
    ///
    /// A frame read from anything but the source the item is known by here is
    /// let go: it was asked for before a relink, an undo or someone else's
    /// edit changed what the item reads, and its pixels are the old reading's.
    pub fn preload(
        &mut self,
        item: Uuid,
        source: &lumit_media::sequence::MediaSource,
        frame: usize,
        target_width: Option<u32>,
        decoded: impl Into<crate::prefetch::Decoded>,
    ) {
        match self.sources.get(&item) {
            Some(known) if known != source => return,
            Some(_) => {}
            None => {
                self.sources.insert(item, source.clone());
            }
        }
        let decoded = match decoded.into() {
            crate::prefetch::Decoded::Picture(picture) => picture,
            #[cfg(not(target_arch = "wasm32"))]
            crate::prefetch::Decoded::Planes(planes) => {
                return self.file_planes(item, frame, planes);
            }
        };
        if frame == 0 {
            self.decoders.live_stills.remove(&item);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.share_out(false, decoded.rgba.len());
        self.frame_cache.insert(
            (item, frame, target_width, None),
            CachedFrame {
                width: decoded.width,
                height: decoded.height,
                rgba: Arc::new(decoded.rgba),
                format: decoded.format,
                once: self.hand_over,
                stamp: source.frame_stamp(frame),
            },
        );
    }

    /// Decode every layer of one comp frame from its plan — the pixels
    /// [`crate::build`] then turns into a draw list. `progress` is called with
    /// the number of jobs finished as each one lands, which is what lets a
    /// Viewer draw an honest bar through the slowest stage of a frame; pass
    /// `&|_| {}` where nobody is watching.
    pub fn decode_comp(
        &mut self,
        comp: Uuid,
        frame: usize,
        jobs: &[CompJob],
        media_epoch: u64,
        progress: &dyn Fn(usize),
    ) -> Result<CompFrame, String> {
        self.await_coming(jobs);
        #[cfg(not(target_arch = "wasm32"))]
        self.forget_video();
        self.comp_decodes += 1;
        self.decoders.next_frame();
        for job in jobs {
            self.settle_job(job);
        }
        // Before a byte is decoded: a machine already at its ceiling gives up
        // the cold half of both stores first, so this frame's rasters land in
        // room that was made for them rather than on top of a cache nobody is
        // about to read.
        self.trim_under_pressure();
        let ready = self.decode_ahead(jobs);
        if crate::cancel::requested() {
            return Err(crate::cancel::CANCELLED.to_owned());
        }
        let mut made = decode_comp(
            &mut self.decoders,
            &mut self.frame_cache,
            &mut self.flow_engine,
            &mut self.synthesis,
            self.refuse_substitution,
            &mut self.flow_cache,
            self.gpu.as_ref(),
            comp,
            frame,
            jobs,
            media_epoch,
            progress,
            &ready,
        )?;
        made.held = self.charge(&made);
        Ok(made)
    }
}

/// The content name of a clip's picture at one shutter moment: its frame-time
/// name and the moment, so the per-effect cache files the two apart.
fn moment_key(source_key: u128, offset: f64) -> u128 {
    let mut h = blake3::Hasher::new();
    h.update(b"shutter-moment/1/");
    h.update(&source_key.to_le_bytes());
    h.update(&offset.to_le_bytes());
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

/// The picture at a moment between two source frames: `a` alone when `blend`
/// is `None`, else `a` and the `ceil` frame combined at `weight`, by flow
/// synthesis when `flow` says so and by a plain crossfade otherwise. The one
/// place a Blend or Flow retime and an accumulation shutter sample make their
/// in-between frame, so the two cannot disagree about what a moment looks like.
///
/// Flow measures through the shared cache and then paints. Splitting the two,
/// rather than calling `interpolate_at` which does both, is what lets the
/// measurement be reused: synthesis differs per moment because the weight
/// does, but the field between two source frames is the same field however
/// many moments are drawn from it, and a slow ramp or an eight-sample shutter
/// draws many.
#[allow(clippy::too_many_arguments)]
fn combine_pair(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    flow_engine: &mut flow_engine::Lazy,
    synthesis: &mut Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
    refuse: bool,
    refused: &mut Option<SynthesisRefusal>,
    flow_cache: &mut flow_store::FlowCache,
    gpu: Option<&lumit_gpu::GpuContext>,
    job: &CompJob,
    a: FramePixels,
    blend: Option<(usize, f32)>,
    flow: Option<&lumit_core::retime::FlowParams>,
) -> Result<Arc<Vec<u8>>, String> {
    let Some((ceil, w)) = blend else {
        return Ok(a.rgba);
    };
    let req2 = Request {
        generation: 0,
        item: job.item,
        source: job.source.clone(),
        frame: ceil,
        target_width: job.target_width,
        slate: None,
        // The retime's other end is read through the same channels, or the
        // crossfade would be between two different pictures.
        channels: job.channels.clone(),
    };
    let mut b = decode(decoders, cache, &req2, false)?;
    b.rgba = deep_pair::matching(b.rgba, b.format, a.format)
        .ok_or_else(|| "incompatible frame formats".to_owned())?;
    b.format = a.format;
    let Some(params) = flow else {
        return Ok(deep_pair::blend(&a, &b, w));
    };
    // A phase at either end is a frame already in hand, whichever engine the
    // layer names, and both engines promise it bit for bit. Answered before
    // either is asked, so the ends of a ramp cost nothing and cannot drift.
    if let Some(frame) = lumit_ml::synthesis::endpoint(&a.rgba, &b.rgba, w) {
        return Ok(Arc::new(frame.to_vec()));
    }
    let float = a.format == lumit_media::decode::PixelFormat::LinearF32;
    let (fw, fh) = (a.width as usize, a.height as usize);
    // The model paints the frame directly and measures nothing, so it sits
    // above every line of the built-in engine's work: a field measured here
    // would be a field nothing reads, paid for again at every shutter moment
    // (docs/impl/addons.md §6.3).
    if params.engine == lumit_core::retime::FlowEngineChoice::Rife {
        match synthesised(synthesis, &a.rgba, &b.rgba, fw, fh, w, float) {
            Ok(painted) => {
                note_synthesis(job.layer, None);
                return Ok(Arc::new(painted));
            }
            // An export carries the refusal out and abandons the file. The
            // pre-flight turns away everything it can see from the document
            // alone, and this is the rest: a pack that opened and then would
            // not run, and a source the model was not trained on (§6.3, §9).
            Err(why) if refuse => {
                let sentence = refusal_sentence(&why);
                *refused = Some(why);
                return Err(sentence);
            }
            Err(why) => note_synthesis(job.layer, Some(why)),
        }
    }
    let set = flow_settings(params);
    if let Some(painted) = painted_on_card(flow_engine.get(gpu)?, flow_cache, job, &a, &b, w, &set)
    {
        return Ok(Arc::new(painted));
    }
    let (fwd, bwd) = flow_for(
        flow_engine,
        flow_cache,
        gpu,
        job.item,
        a.frame,
        ceil,
        || deep_pair::grays(&a, &b, (fw, fh), &set),
        &set,
        true,
    )?;
    let engine = flow_engine.get(gpu)?;
    // The float synthesis gives the eight-bit one's picture without rounding.
    Ok(Arc::new(
        if a.format == lumit_media::decode::PixelFormat::Srgb8 {
            engine.synthesize_at(&a.rgba, &b.rgba, fw, fh, &fwd, &bwd, w, &set)
        } else {
            deep_pair::synthesise(&a, &b, |x, y| {
                engine.synthesize_at_f32(x, y, fw, fh, &fwd, &bwd, w, &set)
            })
        },
    ))
}

fn painted_on_card(
    engine: &mut lumit_flow::FlowEngine,
    flow_cache: &mut flow_store::FlowCache,
    job: &CompJob,
    a: &FramePixels,
    b: &FramePixels,
    phase: f32,
    set: &lumit_flow::FlowSettings,
) -> Option<Vec<u8>> {
    let measured = flow_settings_key(set);
    let samples = match a.format {
        lumit_media::decode::PixelFormat::Srgb8 => lumit_flow::synth::Samples::Byte,
        lumit_media::decode::PixelFormat::Srgb16 => lumit_flow::synth::Samples::Wide,
        lumit_media::decode::PixelFormat::LinearF32 => lumit_flow::synth::Samples::Float,
    };
    let (w, h) = (a.width as usize, a.height as usize);
    let key = (job.item, a.frame, b.frame, measured, true);
    let pair = match flow_cache.card.get(&key) {
        Some(flow_store::CardPair(pair)) => Arc::clone(pair),
        None => {
            let (ga, gb, _) = deep_pair::grays(a, b, (w, h), set);
            let pair = Arc::new(engine.steadied_pair(&ga, &gb, set)?);
            flow_cache
                .card
                .insert(key, flow_store::CardPair(Arc::clone(&pair)));
            pair
        }
    };
    engine.paint(&a.rgba, &b.rgba, w, h, samples, &pair, phase, set)
}

#[allow(clippy::too_many_arguments)] // one worker call; bundling would hide it
fn decode_comp(
    decoders: &mut OpenDecoders,
    cache: &mut lumit_cache::ByteLru<FrameCacheKey, CachedFrame>,
    flow_engine: &mut flow_engine::Lazy,
    synthesis: &mut Option<(
        u64,
        Result<lumit_ml::synthesis::Synthesis, lumit_ml::error::MlError>,
    )>,
    refuse: bool,
    flow_cache: &mut flow_store::FlowCache,
    gpu: Option<&lumit_gpu::GpuContext>,
    comp: Uuid,
    frame: usize,
    jobs: &[CompJob],
    media_epoch: u64,
    progress: &dyn Fn(usize),
    ready: &super::ahead::Ready,
) -> Result<CompFrame, String> {
    let decode_started = web_time::Instant::now();
    let mut layers = Vec::with_capacity(jobs.len());
    let mut slates = HashMap::new();
    let mut moments: HashMap<u128, (Arc<Vec<u8>>, u32, u32)> = HashMap::new();
    for (i, job) in jobs.iter().enumerate() {
        let stood_in = lumit_media::stand_ins();
        let req = Request {
            generation: 0,
            item: job.item,
            source: job.source.clone(),
            frame: job.source_frame,
            target_width: job.target_width,
            slate: None, // the comp path builds its slate below, from natural size
            channels: job.channels.clone(),
        };
        // Missing media renders the slate; nothing else about the layer
        // changes, so transforms, effects and blending all still apply.
        let px = if job.slate {
            let (w, h) = (job.natural_w.max(1), job.natural_h.max(1));
            FramePixels {
                width: w,
                height: h,
                rgba: Arc::clone(
                    slates
                        .entry((w, h))
                        .or_insert_with(|| Arc::new(lumit_media::slate::colour_bars(w, h))),
                ),
                format: lumit_media::decode::PixelFormat::Srgb8,
                frame: job.source_frame,
                item: job.item,
            }
        } else {
            // The last layer this frame that reads these pixels may take
            // them, and any before it copies.
            let last = job.last_read(jobs.get(i + 1..).unwrap_or_default());
            match ready.get(&(job.item, job.source_frame, job.target_width)) {
                Some(px) if job.channels.is_none() => FramePixels {
                    width: px.width,
                    height: px.height,
                    rgba: Arc::clone(&px.rgba),
                    format: px.format,
                    frame: px.frame,
                    item: px.item,
                },
                _ => decode(decoders, cache, &req, last)?,
            }
        };
        // Neighbour frames for a temporal effect, and the motion fields the
        // stack's flow readers want, measured from the raw current frame
        // before it is consumed into `rgba` below.
        let mut temporal = neighbour_frames::of_job(decoders, cache, job);
        let flow_fields = neighbour_fields::neighbour_fields(
            flow_engine,
            flow_cache,
            gpu,
            job,
            &px,
            &temporal,
            stood_in,
        )?;
        // The moments an accumulation motion blur above wants this clip at
        // (empty for a plain layer, so this loop does nothing then). Each is
        // made the way the primary frame is made under a Blend or Flow retime,
        // and a moment that fails to decode is dropped: that sample then shows
        // the frame-time pixels, which degrades the blur, never the frame.
        let source_key = job.source_key();
        // Read off the primary frame before it is combined away: every moment
        // of this clip is the same file at the same width, so they all carry
        // the plate's own sample width (docs/impl/media-io.md §5a).
        let format = px.format;
        // A shutter moment that will not decode is left out, as it always has
        // been, so the refusal an export must not swallow is carried out of the
        // closure rather than read off the error the moment was dropped with.
        let mut refused: Option<SynthesisRefusal> = None;
        let mut shutter: Vec<(f64, Option<Box<CompLayerPixels>>)> = job
            .shutter
            .iter()
            .filter_map(|s| {
                let key = moment_key(source_key, s.offset);
                let hit = job
                    .shutter_flow
                    .is_none()
                    .then(|| moments.get(&key).cloned())
                    .flatten();
                let (rgba, width, height) = match hit {
                    Some(hit) => hit,
                    None => {
                        let sreq = Request {
                            generation: 0,
                            item: job.item,
                            source: job.source.clone(),
                            frame: s.source_frame,
                            target_width: job.target_width,
                            slate: None,
                            // A shutter moment is the same picture at another instant,
                            // so it is read through the same channels.
                            channels: job.channels.clone(),
                        };
                        let spx = decode(decoders, cache, &sreq, false).ok()?;
                        let (width, height) = (spx.width, spx.height);
                        let rgba = combine_pair(
                            decoders,
                            cache,
                            flow_engine,
                            synthesis,
                            refuse,
                            &mut refused,
                            flow_cache,
                            gpu,
                            job,
                            spx,
                            s.blend,
                            job.shutter_flow.as_ref(),
                        )
                        .ok()?;
                        if job.shutter_flow.is_none() {
                            moments.insert(key, (Arc::clone(&rgba), width, height));
                        }
                        (rgba, width, height)
                    }
                };
                Some((
                    s.offset,
                    Some(Box::new(CompLayerPixels {
                        layer: job.layer,
                        at: job.at,
                        elsewhere: Vec::new(),
                        width,
                        height,
                        rgba,
                        format,
                        natural_w: job.natural_w,
                        natural_h: job.natural_h,
                        // A sample render strips temporal inputs anyway, so
                        // none are decoded for a moment.
                        temporal: Vec::new(),
                        flow_fields: Vec::new(),
                        shutter: Vec::new(),
                        // A different picture, so a different name: the
                        // per-effect cache must not hand this moment the
                        // frame-time output.
                        source_key: moment_key(source_key, s.offset),
                        source_frame: i64::try_from(s.source_frame).unwrap_or(0),
                        blend: s.blend.map(|(b, w)| (i64::try_from(b).unwrap_or(0), w)),
                    })),
                ))
            })
            .collect();
        // A moment the model would not paint is a moment missing from an
        // exported frame's blur, which is the same silent downgrade one frame
        // further down (docs/08 §3.1).
        if let Some(why) = &refused {
            return Err(refusal_sentence(why));
        }
        // A Sequence layer across an edit point: the other clip is decoded as
        // the job it is. After the flow above, which is never measured across
        // a cut. One that fails is dropped, as any neighbour is.
        let mut under: Option<(f64, Option<CompLayerPixels>)> = None;
        for cut in &job.cuts {
            let mut other = |other: &CompJob| {
                decode_comp(
                    decoders,
                    cache,
                    flow_engine,
                    synthesis,
                    refuse,
                    flow_cache,
                    gpu,
                    comp,
                    frame,
                    std::slice::from_ref(other),
                    media_epoch,
                    &|_| {},
                    &super::ahead::Ready::new(),
                )
                .ok()
                .and_then(|decoded| decoded.layers.into_iter().next())
            };
            match cut {
                Cut::Neighbour(offset, clip) => {
                    if let Some(rgba) = other(clip)
                        .filter(|p| (p.width, p.height) == (px.width, px.height))
                        .and_then(|p| deep_pair::matching(p.rgba, p.format, format))
                    {
                        temporal.push((*offset, rgba));
                    }
                }
                Cut::Moment(offset, None) => shutter.push((*offset, None)),
                Cut::Moment(offset, Some(clip)) => {
                    if let Some(p) = other(clip) {
                        shutter.push((*offset, Some(Box::new(p))));
                    }
                }
                Cut::Under(gain, clip) => {
                    under = Some((*gain, clip.as_ref().and_then(&mut other)));
                }
            }
        }
        if crate::cancel::requested() {
            return Err(crate::cancel::CANCELLED.to_owned());
        }
        let (width, height) = (px.width, px.height);
        let mut rgba = combine_pair(
            decoders,
            cache,
            flow_engine,
            synthesis,
            refuse,
            &mut refused,
            flow_cache,
            gpu,
            job,
            px,
            job.blend,
            job.flow.as_ref(),
        )?;
        // A fade or a dissolve, last, so it crossfades the pictures the two
        // clips would each have shown alone. See [`Cut::Under`] for the fit.
        // The frame may be the cache's own, so the fade writes to a copy.
        if let Some((gain, below)) = under {
            crate::overlap::dissolve(&mut rgba, (width, height, format), below.as_ref(), gain);
        }
        layers.push(CompLayerPixels {
            layer: job.layer,
            at: job.at,
            elsewhere: Vec::new(),
            width,
            height,
            rgba,
            format,
            natural_w: job.natural_w,
            natural_h: job.natural_h,
            temporal,
            flow_fields,
            shutter,
            source_key,
            source_frame: i64::try_from(job.source_frame).unwrap_or(0),
            blend: job.blend.map(|(b, w)| (i64::try_from(b).unwrap_or(0), w)),
        });
        // One more source frame in hand. Reported after the layer is filed, so
        // "n of m done" is true of what has actually been decoded.
        progress(layers.len());
    }
    Ok(CompFrame {
        comp,
        frame,
        media_epoch,
        layers: crate::placed::fold(layers),
        render_cost: decode_started.elapsed(),
        // Charged by the pool, which is the thing that holds the ledger. The
        // free function stays free of it so a test can decode without one.
        held: None,
    })
}
