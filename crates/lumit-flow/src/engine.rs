use super::*;

impl FlowEngine {
    /// Try for a GPU of our own (headless); fall back to CPU quietly.
    pub fn new_auto() -> Self {
        match lumit_gpu::GpuContext::headless() {
            Ok(ctx) => Self::with_context(&ctx),
            Err(_) => Self::cpu(),
        }
    }

    pub fn gpu_synthesis(&self) -> bool {
        self.synth.is_some()
    }

    /// Share an existing device (the app's). Falls back to CPU if the flow
    /// pipelines cannot be built on it.
    pub fn with_context(ctx: &lumit_gpu::GpuContext) -> Self {
        FlowEngine {
            gpu: gpu::GpuFlow::new(ctx).ok(),
            synth: synth::GpuSynth::new(ctx).ok(),
        }
    }

    pub fn cpu() -> Self {
        FlowEngine {
            gpu: None,
            synth: None,
        }
    }

    pub fn backend(&self) -> &'static str {
        match (self.gpu.is_some(), self.synth.is_some()) {
            (true, true) => "dis-gpu",
            (true, false) => "dis-gpu/cpu-synth",
            (false, true) => "dis-cpu/gpu-synth",
            (false, false) => "dis-cpu",
        }
    }

    /// Both flow directions at the frames' own resolution, on whichever
    /// backend is live, under explicit settings.
    ///
    /// The GPU expresses every setting (the plan takes the pyramid floor, the
    /// per-level uniform the iteration cap and smoothing sigma, the refinement
    /// count scales by depth as the CPU's does). A GPU *fault* - a lost device,
    /// a failed pipeline - degrades this engine to the CPU oracle for the rest
    /// of its life rather than risking a differently-measured field.
    pub fn flow_pair_with(
        &mut self,
        a: &Gray,
        b: &Gray,
        set: &FlowSettings,
    ) -> (FlowField, FlowField) {
        if let Some(g) = self.gpu.as_mut() {
            match g.flow_pair_with(a, b, set) {
                Ok(pair) => return pair,
                Err(gpu::FlowError::NoRoom) => {
                    return (FlowField::zeroed(a.w, a.h), FlowField::zeroed(b.w, b.h))
                }
                Err(_) => self.gpu = None,
            }
        }
        flow_pair_with(a, b, set)
    }

    /// Both flow directions between two **GPU pictures**, at the settings'
    /// working resolution (docs/08 §3.2).
    ///
    /// This is how a picture that only exists on the card gets measured: an
    /// adjustment layer's composite of everything below it, or a Precomp's own
    /// render. `None` — no GPU backend, a size mismatch, a device fault — means
    /// the caller has no field and its flow-consuming effect degrades to a
    /// passthrough, which is the same answer it got before any of this existed.
    /// There is deliberately no CPU fallback: the oracle cannot see a texture
    /// without the readback this exists to avoid.
    pub fn flow_pair_textures(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
    ) -> Option<(FlowField, FlowField)> {
        let g = self.gpu.as_mut()?;
        match g.flow_pair_textures(a, b, set) {
            Ok(pair) => Some(pair),
            Err(gpu::FlowError::NoRoom) => None,
            Err(_) => {
                self.gpu = None;
                None
            }
        }
    }

    pub fn interpolate_at(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        phi: f32,
        set: &FlowSettings,
    ) -> Vec<u8> {
        if phi <= 0.0 {
            return a.to_vec();
        }
        if phi >= 1.0 {
            return b.to_vec();
        }
        let (ga, gb, _) = grays_at::<Bytes>(a, b, w, h, set);
        if let Some(px) = self
            .steadied_pair(&ga, &gb, set)
            .and_then(|pair| self.paint(a, b, w, h, synth::Samples::Byte, &pair, phi, set))
        {
            return px;
        }
        let (fwd, bwd) = self.flow_pair_with(&ga, &gb, set);
        // Each field is steadied against the other as measured, before either
        // is changed, so both borrow from the same confidence.
        let (fwd, bwd) = (borrow_uncertain(&fwd, &bwd), borrow_uncertain(&bwd, &fwd));
        self.synthesize_at(a, b, w, h, &fwd, &bwd, phi, set)
    }

    pub fn steadied_pair(
        &mut self,
        a: &Gray,
        b: &Gray,
        set: &FlowSettings,
    ) -> Option<steady::CardPair> {
        self.synth.as_ref()?;
        let steadied = self.gpu.as_mut()?.steadied_pair(a, b, set);
        self.or_give_up(steadied)
    }

    /// The picture at `phi` between two on the card, by the arithmetic
    /// [`Self::synthesize_at_f32`] has.
    pub fn picture_between(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        phi: f32,
        set: &FlowSettings,
    ) -> Option<wgpu::Texture> {
        let synth = self.synth.as_ref()?;
        let painted = self
            .gpu
            .as_mut()?
            .steadied_pair_textures(a, b, set)
            .and_then(|pair| synth.paint_pictures(a, b, &pair, phi, set));
        self.or_give_up(painted)
    }

    pub fn measured_texture(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
        turned: bool,
    ) -> Option<wgpu::Texture> {
        let measured = self.gpu.as_mut()?.measured_texture(a, b, set, turned);
        self.or_give_up(measured)
    }

    pub fn measured_from(
        &mut self,
        a: &Gray,
        b: &Gray,
        set: &FlowSettings,
        size: (u32, u32),
    ) -> Option<wgpu::Texture> {
        let measured = self.gpu.as_mut()?.measured_from(a, b, set, size);
        self.or_give_up(measured)
    }

    pub fn steadied_textures(
        &mut self,
        a: &wgpu::Texture,
        b: &wgpu::Texture,
        set: &FlowSettings,
    ) -> Option<[wgpu::Texture; 2]> {
        let steadied = self.gpu.as_mut()?.steadied_textures(a, b, set);
        self.or_give_up(steadied)
    }

    fn or_give_up<T>(&mut self, made: Result<T, gpu::FlowError>) -> Option<T> {
        match made {
            Ok(made) => Some(made),
            Err(gpu::FlowError::NoRoom | gpu::FlowError::DimensionMismatch) => None,
            Err(_) => {
                self.gpu = None;
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        samples: synth::Samples,
        pair: &steady::CardPair,
        phi: f32,
        set: &FlowSettings,
    ) -> Option<Vec<u8>> {
        if phi <= 0.0 || phi >= 1.0 {
            return Some(if phi <= 0.0 { a } else { b }.to_vec());
        }
        match self
            .synth
            .as_ref()?
            .paint(a, b, w, h, samples, pair, phi, set)
        {
            Ok(px) => Some(px),
            Err(gpu::FlowError::NoRoom) => Some(a.to_vec()),
            Err(_) => {
                self.synth = None;
                None
            }
        }
    }

    /// Paint the frame at `phi` from flow that has *already* been measured —
    /// the second half of [`Self::interpolate_at`].
    ///
    /// Separating the halves is what lets a caller cache the measurement: the
    /// field between two source frames is one field however many phases are
    /// drawn from it, and a slow ramp draws many. `fwd`/`bwd` are at their own
    /// (working) resolution, which need not be the frames', and the caller
    /// hands them steadied ([`borrow_uncertain`]), which it caches for the
    /// same reason.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_at(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        fwd: &FlowField,
        bwd: &FlowField,
        phi: f32,
        set: &FlowSettings,
    ) -> Vec<u8> {
        if phi <= 0.0 {
            return a.to_vec();
        }
        if phi >= 1.0 {
            return b.to_vec();
        }
        // The card paints straight from the working-resolution field: no
        // upsample, no per-pixel CPU, no round trip. A failure here costs
        // speed, never the frame.
        if let Some(s) = self.synth.as_ref() {
            match s.synthesize(a, b, w, h, fwd, bwd, phi, set) {
                Ok(px) => return px,
                Err(gpu::FlowError::NoRoom) => return a.to_vec(),
                Err(_) => self.synth = None,
            }
        }
        self.synthesize_cpu::<Bytes>(a, b, w, h, fwd, bwd, phi, set)
    }

    /// [`Self::synthesize_at`] for scene-linear float frames
    /// (`lumit_media::decode::PixelFormat::LinearF32`), sixteen bytes a pixel.
    ///
    /// **This one always takes the CPU path**. [`Self::paint`] does the same
    /// sums on the card, and this is what is left when it can't.
    #[allow(clippy::too_many_arguments)]
    pub fn synthesize_at_f32(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        fwd: &FlowField,
        bwd: &FlowField,
        phi: f32,
        set: &FlowSettings,
    ) -> Vec<u8> {
        if phi <= 0.0 {
            return a.to_vec();
        }
        if phi >= 1.0 {
            return b.to_vec();
        }
        self.synthesize_cpu::<Floats>(a, b, w, h, fwd, bwd, phi, set)
    }

    /// The CPU synthesis, at whichever width. Here the field *must* be brought
    /// up to frame size, since the synthesis indexes it per output pixel.
    #[allow(clippy::too_many_arguments)]
    fn synthesize_cpu<T: Texel>(
        &mut self,
        a: &[u8],
        b: &[u8],
        w: usize,
        h: usize,
        fwd: &FlowField,
        bwd: &FlowField,
        phi: f32,
        set: &FlowSettings,
    ) -> Vec<u8> {
        let reduced = fwd.w != w || fwd.h != h;
        let hud = set.hud_guard.then(|| {
            let ga = to_gray_as::<T>(a, w, h);
            let ga = if reduced {
                let mut g = ga;
                while g.w > fwd.w {
                    g = downsample(&g);
                }
                g
            } else {
                ga
            };
            let raw = hud_weights(&ga, fwd);
            if reduced {
                weights_to_size(&raw, ga.w, ga.h, w, h)
            } else {
                raw
            }
        });
        let (f, g);
        let (fwd, bwd) = if reduced {
            f = upsample_field(fwd, w, h);
            g = upsample_field(bwd, w, h);
            (&f, &g)
        } else {
            (fwd, bwd)
        };
        synthesize_with_as::<T>(a, b, w, h, fwd, bwd, phi, set, hud.as_deref())
    }
}
