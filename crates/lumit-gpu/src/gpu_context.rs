use super::*;

impl GpuContext {
    /// Wrap an existing device/queue (eframe's render state — wgpu handles
    /// are internally reference-counted, so cloning shares the one device).
    /// This is the running application's real display adapter.
    ///
    /// The adapter is not in hand here, so [`Self::sample_count`] answers 1:
    /// a context built this way composites without anti-aliasing. Callers that
    /// already hold a context want [`Self::clone_handle`] instead, which keeps
    /// what the adapter said.
    pub fn from_parts(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            video_queues: None,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            adapter: None,
            device,
            queue,
            software: false,
            working: std::cell::Cell::new(WORKING_FORMAT),
            // Not knowable from a device alone, and the safe answer for a
            // memory report is the one that does not claim the card's frames
            // are inside this process when they may not be.
            unified_memory: false,
            sample_flags: wgpu::TextureFormatFeatureFlags::empty(),
            other_sample_flags: [wgpu::TextureFormatFeatureFlags::empty(); 2],
            depth_sample_flags: wgpu::TextureFormatFeatureFlags::empty(),
            frame: std::cell::RefCell::new(None),
            frame_uniforms: Default::default(),
            staging: Default::default(),
            #[cfg(any(
                all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
                all(target_os = "macos", feature = "shared-texture-macos")
            ))]
            planes: Default::default(),
            staged: Default::default(),
            lending: Default::default(),
            uniform_pool: Default::default(),
            image_views: Default::default(),
            frame_depth: std::cell::Cell::new(0),
            unsent: Default::default(),
            passes_held: Default::default(),
            to_blank: Default::default(),
            pool: std::cell::RefCell::new(Vec::new()),
            scratch: Default::default(),
            work_made: std::cell::Cell::new(0),
            ledger: lumit_budget::Ledger::new(),
            frame_charge: std::cell::RefCell::new(None),
            frame_credit: std::cell::Cell::new(0),
            overdrawn: std::cell::Cell::new(0),
            last_overdrawn: std::cell::Cell::new(0),
            submits: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            // No callback is installed on a device somebody else opened, so
            // this stays down: a context built this way does not know when its
            // device goes, and never claims to.
            lost: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            in_flight: InFlight::default(),
            batches_in_flight: Default::default(),
            noted: std::cell::RefCell::new(Vec::new()),
            last_submission: std::cell::RefCell::new(None),
            frames_in_flight: Default::default(),
            subcomposite: false,
            submitted: Default::default(),
            over_budget: Default::default(),
        }
    }

    /// [`Self::from_parts`] over the same device as `other`, **on `other`'s ledger and gate**.
    ///
    /// # In plain terms
    ///
    /// One card, one account of it. A second context over the same device is
    /// spending the same video memory, so giving it a ledger of its own would
    /// leave two of them each believing they had the whole card — which is the
    /// one thing docs/13 §3's "one component owns memory" is there to prevent.
    /// The engine's compute side-paths (flow synthesis, the decode pool's
    /// colour conversion) are built this way.
    ///
    /// The adapter's answers are not carried, exactly as [`Self::from_parts`]
    /// does not carry them: these are compute paths that never multisample. A
    /// caller that wants them wants [`Self::clone_handle`].
    #[must_use]
    pub fn sharing(other: &Self) -> Self {
        Self {
            staging: std::sync::Arc::clone(&other.staging),
            ledger: std::sync::Arc::clone(&other.ledger),
            over_budget: std::sync::Arc::clone(&other.over_budget),
            ..Self::from_parts(other.device.clone(), other.queue.clone())
        }
    }

    /// The count this context will actually give for `requested` — the project
    /// setting resolved against what the adapter said (see
    /// [`Self::sample_flags`]). Never fails and never exceeds what the card
    /// offers: a machine that will not multisample simply gets 1.
    #[must_use]
    pub fn sample_count(&self, requested: u32) -> u32 {
        sample_count_from(self.working_sample_flags(), requested)
    }

    /// The count a frame that cuts 3D layers by depth draws at: `requested`
    /// when the depth takes it too, or the most both formats give.
    #[must_use]
    pub fn cut_sample_count(&self, requested: u32) -> u32 {
        sample_count_from(
            self.working_sample_flags() & self.sample_flags & self.depth_sample_flags,
            requested,
        )
    }

    fn working_sample_flags(&self) -> wgpu::TextureFormatFeatureFlags {
        match self.working() {
            wgpu::TextureFormat::Rgba8Unorm => self.other_sample_flags[0],
            wgpu::TextureFormat::Rgba32Float => self.other_sample_flags[1],
            _ => self.sample_flags,
        }
    }

    #[must_use]
    pub fn working_in<T>(&self, format: wgpu::TextureFormat, draw: impl FnOnce() -> T) -> T {
        let before = self.working.replace(format);
        let drawn = draw();
        self.working.set(before);
        drawn
    }

    pub fn working(&self) -> wgpu::TextureFormat {
        self.working.get()
    }

    /// Set the working format for the renders that follow — the project's
    /// colour depth in bits (8, 16 or 32).
    ///
    /// Called at the top of a render rather than per pass: every texture inside
    /// one frame has to agree, or a pass would draw into a target its pipeline
    /// was not built for.
    ///
    /// Thirty-two bits needs `FLOAT32_FILTERABLE`, because every intermediate is
    /// sampled. A card without it gets sixteen and the picture is softer rather
    /// than absent, which is the rule the multisample fallback follows too.
    pub fn set_working_bits(&self, bits: u32) {
        let wanted = working_format_for(bits);
        let usable = if wanted == wgpu::TextureFormat::Rgba32Float
            && !self
                .device
                .features()
                .contains(wgpu::Features::FLOAT32_FILTERABLE)
        {
            WORKING_FORMAT
        } else {
            wanted
        };
        self.working.set(usable);
    }

    /// A second handle on the same device and queue, keeping what the adapter
    /// reported. wgpu handles are internally reference-counted, so this shares
    /// the one device; unlike [`Self::from_parts`] it does not throw away
    /// [`Self::sample_flags`] or [`Self::software`], which is why every in-engine
    /// re-borrow (the realiser's owned handle, the flow crate's) uses it.
    #[must_use]
    pub fn clone_handle(&self) -> Self {
        Self {
            device: self.device.clone(),
            queue: self.queue.clone(),
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            video_queues: self.video_queues.clone(),
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            adapter: self.adapter.clone(),
            software: self.software,
            working: std::cell::Cell::new(self.working.get()),
            unified_memory: self.unified_memory,
            sample_flags: self.sample_flags,
            other_sample_flags: self.other_sample_flags,
            depth_sample_flags: self.depth_sample_flags,
            frame: std::cell::RefCell::new(None),
            frame_uniforms: Default::default(),
            staging: std::sync::Arc::clone(&self.staging),
            #[cfg(any(
                all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
                all(target_os = "macos", feature = "shared-texture-macos")
            ))]
            planes: std::sync::Arc::clone(&self.planes),
            staged: Default::default(),
            lending: Default::default(),
            uniform_pool: self.uniform_pool.clone(),
            image_views: Default::default(),
            frame_depth: std::cell::Cell::new(0),
            unsent: Default::default(),
            passes_held: Default::default(),
            to_blank: Default::default(),
            pool: std::cell::RefCell::new(Vec::new()),
            scratch: std::sync::Arc::clone(&self.scratch),
            work_made: std::cell::Cell::new(0),
            // The ledger is shared, not copied: two contexts drawing one frame
            // are spending one card's memory.
            ledger: std::sync::Arc::clone(&self.ledger),
            frame_charge: std::cell::RefCell::new(None),
            frame_credit: std::cell::Cell::new(0),
            overdrawn: std::cell::Cell::new(0),
            last_overdrawn: std::cell::Cell::new(0),
            submits: std::sync::Arc::clone(&self.submits),
            lost: std::sync::Arc::clone(&self.lost),
            in_flight: std::sync::Arc::clone(&self.in_flight),
            batches_in_flight: std::sync::Arc::clone(&self.batches_in_flight),
            noted: std::cell::RefCell::new(Vec::new()),
            last_submission: std::cell::RefCell::new(None),
            frames_in_flight: std::sync::Arc::clone(&self.frames_in_flight),
            subcomposite: self.subcomposite,
            submitted: std::sync::Arc::clone(&self.submitted),
            over_budget: std::sync::Arc::clone(&self.over_budget),
        }
    }

    /// Has this device been lost? Cheap enough to ask once a turn, which is
    /// what the render worker does.
    ///
    /// Never clears: a lost device does not come back, and the answer is only
    /// useful to whoever is about to throw the context away. A rebuilt context
    /// is a new one, with a flag of its own that starts down.
    #[must_use]
    pub fn device_lost(&self) -> bool {
        self.lost.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Lose this device on purpose — the only way to test the recovery path
    /// without a driver crash to hand.
    ///
    /// Not a fake: `destroy` really does take the device away, so every later
    /// use of this context fails exactly as it would after a driver reset, and
    /// the flag above is raised by the *real* callback rather than by this
    /// function.
    ///
    /// The wait is not politeness. wgpu delivers that callback from a maintain
    /// pass, and only once the queue has drained — so a destroy with work still
    /// in flight is not reported until some later poll. In the engine that is
    /// exactly right (the worker polls every turn and hears about it on one of
    /// them); in a test it would be a race, so this waits for the queue and the
    /// news arrives before the call returns.
    pub fn simulate_device_loss(&self) {
        self.device.destroy();
        self.device.poll(wgpu::Maintain::Wait);
    }
}

impl GpuContext {
    pub fn headless() -> Result<Self, GpuError> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if let Some(ctx) = desktop_device::existing() {
            return Ok(ctx);
        }
        Self::headless_unshared()
    }

    pub(super) fn headless_unshared() -> Result<Self, GpuError> {
        #[cfg(windows)]
        let _opening = device::opening();
        // The backend is pinned on all three platforms, in every build. Two
        // reasons: the zero-copy Viewer hand-off reaches through wgpu to a
        // *specific* backend's device, and with the CPU read-back transport
        // gone there is no build left that wants a mixed-backend instance.
        // Pinning also fixes the hybrid iGPU+dGPU case described below.
        //
        // `WGPU_POWER_PREF=low` puts the engine on the integrated card of a
        // two-card machine, so it can be timed as a laptop without one.
        #[cfg(not(target_arch = "wasm32"))]
        let adapter = preferred_adapter().ok_or(GpuError::NoAdapter)?;
        // The browser's, asked for once before anything was drawn
        // ([`prepare_web`]), because the page can't wait for a promise in place.
        #[cfg(target_arch = "wasm32")]
        let (adapter, (device, queue), lost) = {
            let (adapter, device, queue, lost) = device::web_device()?;
            (adapter, (device, queue), lost)
        };
        // The one moment an adapter is in hand, which is the only place Vulkan
        // will say how big the card is (see [`video_memory_bytes`]).
        #[cfg(any(
            all(target_os = "linux", feature = "shared-texture-linux"),
            all(any(windows, target_os = "linux"), feature = "desktop-vulkan")
        ))]
        let _ = ADAPTER_VIDEO_MEMORY.set(device_local_bytes(&adapter));
        // The Linux DMA-BUF path needs the external-memory device extensions
        // enabled at device-creation time, which wgpu's default Vulkan device does
        // not do. Open the device ourselves with them appended. A card that can't
        // enable them opens a plain device, which renders but leaves the Viewer
        // with nothing to show, so the reason is kept for the diagnostics file.
        //
        // The device also asks for the adapter's own format features where the
        // card has them, which is what makes 8× anti-aliasing legal rather than
        // merely advertised (see [`usable_sample_flags`]). A card without them
        // opens as before and is held to 4×.
        // FLOAT32_FILTERABLE rides in the same "ask if the card has it" mask.
        // A float source (OpenEXR) uploads as `Rgba32Float` and is then sampled
        // like any other layer, and sampling a 32-bit float texture with a
        // filtering sampler is a validation error without it. A card that does
        // not offer it gets the half-float upload instead (see
        // [`ColourEngine::upload_float_frame`]) — softer, never an error, the
        // same shape as the multisample fallback beside it.
        //
        // The widest texture is the card's own, so the largest picture setting
        // can reach it. Every other limit stays what every card guarantees.
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let ((device, queue), video_queues) = device::open(&adapter, |descriptor| {
            match desktop_vulkan::open(&adapter, descriptor) {
                Ok((device, queues)) => Ok((device, Some(queues))),
                Err(reason) => {
                    note!("lumit-gpu: Vulkan Video unavailable: {reason}");
                    device::request(&adapter, descriptor).map(|device| (device, None))
                }
            }
        })?;
        #[cfg(all(
            target_os = "linux",
            feature = "shared-texture-linux",
            not(feature = "desktop-vulkan")
        ))]
        let (device, queue) = device::open(&adapter, |descriptor| {
            shared_linux::open_device(&adapter, descriptor)
                .or_else(|why| shared_linux::plain_device(&adapter, descriptor, why))
        })?;
        #[cfg(not(any(
            all(feature = "desktop-vulkan", any(windows, target_os = "linux")),
            all(target_os = "linux", feature = "shared-texture-linux"),
            target_arch = "wasm32"
        )))]
        let (device, queue) =
            device::open(&adapter, |descriptor| device::request(&adapter, descriptor))?;

        let ctx = Self::opened(adapter, device, queue);
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let ctx = Self {
            video_queues,
            ..ctx
        };
        #[cfg(target_arch = "wasm32")]
        let ctx = Self { lost, ..ctx };
        Ok(ctx)
    }

    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub(super) fn reopened(&self) -> Option<Self> {
        #[cfg(windows)]
        let _opening = device::opening();
        let adapter = self.adapter.clone()?;
        let (device, queue) = desktop_vulkan::reopen(&adapter, &self.device)?;
        Some(Self {
            video_queues: self.video_queues.clone(),
            ..Self::opened(adapter, device, queue)
        })
    }

    fn opened(adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let software = matches!(
            adapter.get_info().device_type,
            wgpu::DeviceType::Cpu | wgpu::DeviceType::Other
        );
        // Integrated and software adapters draw from system memory; a discrete
        // card has its own. Metal reports Apple Silicon as integrated, which is
        // the case this exists for.
        let unified_memory = !matches!(
            adapter.get_info().device_type,
            wgpu::DeviceType::DiscreteGpu
        );
        // Which adapter was picked is the first thing anyone asks when the
        // Viewer is black or a hybrid-GPU machine chose the wrong card, so the
        // line is printed on every run. It used to be opt-in behind
        // `LUMIT_GPU_DEBUG`, on the grounds that it was noise. Then a laptop
        // with two cards crashed on its first frame, and the report had to go
        // round twice because the one line that explained it was the one
        // nobody had been told to ask for. One line per context is a price
        // worth paying for a report that answers itself.
        //
        // On Linux the line ends with the card's device node, which is what the
        // Flutter runner compares against the card *it* is on before it takes
        // the Viewer's texture (see [`drm`]). Read here because the adapter is
        // in hand here and nowhere else.
        #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
        let drm_device = shared_linux::drm_device(&adapter);
        #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
        let _ = ADAPTER_DRM_DEVICE.set(drm_device);
        {
            let info = adapter.get_info();
            #[cfg(all(target_os = "linux", feature = "shared-texture-linux"))]
            let node = format!(", {drm_device}");
            #[cfg(not(all(target_os = "linux", feature = "shared-texture-linux")))]
            let node = "";
            let summary = format!(
                "{} ({:?}, backend {:?}, driver {}{node})",
                info.name, info.device_type, info.backend, info.driver_info,
            );
            note!("lumit-gpu: adapter selected: {summary}");
            // Kept for the bridge, which writes it to the diagnostics file once
            // a session (see [`adapter_summary`]).
            let _ = ADAPTER_SUMMARY.set(summary);
            card::keep(&info.name);
            let _ = ADAPTER_IDS.set((info.vendor, info.device));
        }
        // wgpu's defaults for both of these panic. An engine crate may not panic
        // (docs/14-ENGINEERING-RULES.md), and neither condition is recoverable
        // *here*: a validation error means a frame is wrong, a lost device means
        // every later frame fails and the surrounding code already treats a
        // failed render as a dropped frame. So the deliberate behaviour is to
        // report and carry on, in the same shape as the rest of the workspace's
        // diagnostics, rather than to take the process down mid-edit.
        let over_budget = std::sync::Arc::<frame_budget::Gate>::default();
        let gate = std::sync::Arc::clone(&over_budget);
        device.on_uncaptured_error(Box::new(move |e| {
            let error = error_chain(&e);
            gate.note_error(&error);
            report(&error);
        }));
        // A lost device is survivable, but only if somebody hears about it. The
        // driver calls this on a thread and at a moment of its own choosing, so
        // all it may do is raise the flag; the render worker reads it between
        // frames and rebuilds on the road docs/13 §4 sets out.
        let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let raise = std::sync::Arc::clone(&lost);
            device.set_device_lost_callback(move |reason, msg| {
                let said = format!("lumit-gpu: device lost ({reason:?}): {msg}");
                note!("{said}");
                diagnose(&said);
                raise.store(true, std::sync::atomic::Ordering::Relaxed);
            });
        }

        // Ask the adapter once, here, while it is still in hand: nothing
        // downstream holds one, and the answer never changes for a given device.
        // Held to what *this device* will accept, not to what the card can do:
        // the two differ whenever the adapter-specific feature is unavailable.
        let samples_for = |format| {
            usable_sample_flags(
                adapter.get_texture_format_features(format).flags,
                device.features(),
            )
        };
        let sample_flags = samples_for(WORKING_FORMAT);
        let other_sample_flags = [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba32Float,
        ]
        .map(samples_for);
        let depth_sample_flags = usable_sample_flags(
            adapter
                .get_texture_format_features(wgpu::TextureFormat::Depth32Float)
                .flags,
            device.features(),
        );
        // Publish it for the reporting path (see `ADAPTER_SAMPLE_FLAGS`); the
        // first context to open wins and every later one agrees with it.
        let _ = ADAPTER_SAMPLE_FLAGS.set(sample_flags);
        let _ = ADAPTER_FLOAT32_FILTERABLE.set(
            device
                .features()
                .contains(wgpu::Features::FLOAT32_FILTERABLE),
        );

        // The governor's ceiling, from what this adapter actually reports rather
        // than from a constant (docs/13 §3). It matters in both directions: a
        // 24 GB card told it had the fallback 2 GB would declare itself full
        // with 22 GB free and step the ladder down for no reason, and a 4 GB
        // card told the same would hand out twice what it has and lose the
        // device. `video_memory_bytes` answers 0 where the platform will not
        // say, which is where the fallback belongs and the only place it is
        // used. Host memory is left at its fallback here — a graphics context
        // has no business asking what the machine has — and the frontend sets
        // it from the figure it already reads (`set_budget`).
        let ledger = lumit_budget::Ledger::new();
        let (known_vram, known_ram) = lumit_budget::machine();
        let reported = if known_vram == 0 {
            video_memory_bytes()
        } else {
            known_vram
        };
        let (vram_budget, ram_budget) =
            lumit_budget::budgets_for(reported, known_ram, unified_memory);
        ledger.set_budget(lumit_budget::Tier::Vram, vram_budget);
        ledger.set_budget(lumit_budget::Tier::Ram, ram_budget);

        Self {
            device,
            queue,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            video_queues: None,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            adapter: Some(adapter),
            software,
            working: std::cell::Cell::new(WORKING_FORMAT),
            unified_memory,
            sample_flags,
            other_sample_flags,
            depth_sample_flags,
            frame: std::cell::RefCell::new(None),
            frame_uniforms: Default::default(),
            staging: Default::default(),
            #[cfg(any(
                all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
                all(target_os = "macos", feature = "shared-texture-macos")
            ))]
            planes: Default::default(),
            staged: Default::default(),
            lending: Default::default(),
            uniform_pool: Default::default(),
            image_views: Default::default(),
            frame_depth: std::cell::Cell::new(0),
            unsent: Default::default(),
            passes_held: Default::default(),
            to_blank: Default::default(),
            pool: std::cell::RefCell::new(Vec::new()),
            scratch: Default::default(),
            work_made: std::cell::Cell::new(0),
            ledger,
            frame_charge: std::cell::RefCell::new(None),
            frame_credit: std::cell::Cell::new(0),
            overdrawn: std::cell::Cell::new(0),
            last_overdrawn: std::cell::Cell::new(0),
            submits: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            lost,
            in_flight: InFlight::default(),
            batches_in_flight: Default::default(),
            noted: std::cell::RefCell::new(Vec::new()),
            last_submission: std::cell::RefCell::new(None),
            frames_in_flight: Default::default(),
            subcomposite: false,
            submitted: Default::default(),
            over_budget,
        }
    }
}
