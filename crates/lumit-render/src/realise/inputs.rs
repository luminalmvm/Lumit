use super::*;

impl Realiser<'_> {
    /// The baked input transform for one colour space name, or `None` for the
    /// built-in interpretation — which is the answer for an unassigned item, a
    /// project with no config, a config that is not usable, and a name the
    /// loaded config does not have.
    pub(super) fn input_transform(
        &self,
        space: &Option<String>,
    ) -> Option<&lumit_gpu::OcioArtefact> {
        self.colour_inputs?.get(space.as_deref())
    }

    /// Source pixels to a linear working texture, whichever width they arrived
    /// at. Every picture that comes from a file goes through here — a layer's
    /// own, a matte source's, a depth pass fed to an effect — so there is one
    /// answer to "what happens to a float plate" rather than three.
    pub(super) fn upload_source(
        &self,
        rgba: &[u8],
        w: u32,
        h: u32,
        format: lumit_media::decode::PixelFormat,
        colour_space: &Option<String>,
        premultiply: bool,
    ) -> wgpu::Texture {
        use lumit_media::decode::PixelFormat;
        let ocio = self.input_transform(colour_space);
        match format {
            PixelFormat::LinearF32 => {
                let src = self.engine.upload_float_frame(&self.ctx, rgba, w, h);
                match ocio {
                    None if premultiply => self.fx.premultiply(&self.ctx, &src),
                    None => src,
                    _ if premultiply => self
                        .engine
                        .linearise_premultiplied(&self.ctx, &src, ocio, false),
                    _ => self
                        .engine
                        .linearise_into(&self.ctx, &src, ocio, src.format()),
                }
            }
            PixelFormat::Srgb8 => {
                let src = self.engine.upload_srgb8(&self.ctx, rgba, w, h);
                if premultiply {
                    return self
                        .engine
                        .linearise_premultiplied(&self.ctx, &src, ocio, false);
                }
                self.engine.linearise_through(&self.ctx, &src, ocio)
            }
            PixelFormat::Srgb16 => {
                let src = self.engine.upload_srgb16(&self.ctx, rgba, w, h);
                if premultiply {
                    return self
                        .engine
                        .linearise_premultiplied(&self.ctx, &src, ocio, true);
                }
                self.engine.linearise_codes(&self.ctx, &src, ocio)
            }
        }
    }

    pub(super) fn layer_clock(&self) -> Option<crate::profile::clock::LayerClock<'_>> {
        self.profiler.and_then(|p| p.start_layer(&self.ctx))
    }

    pub(super) fn layer_done(
        &self,
        l: &CompLayerDraw,
        clock: Option<crate::profile::clock::LayerClock<'_>>,
    ) {
        if let Some(p) = self.profiler {
            p.end_layer(&self.ctx, l, clock);
        }
    }

    /// Read a layer's lenses (a kept lens's text, or a `lens_file` path) into
    /// (content hash, text) slots, 1:1 with the stack's lens ops. A `None`
    /// slot (unset, missing on disk, unreadable) degrades to the picked
    /// library lens inside the bake — a labelled fallback, never a fault.
    /// No cache, deliberately: a .lens file is about a kilobyte, the read
    /// is microseconds beside the frame it feeds, and the GPU bake cache
    /// keys on the CONTENT hash — so an edited file takes effect on the
    /// next frame instead of whenever a path-keyed cache is purged.
    pub(super) fn load_flare_lens(
        &self,
        files: &[Option<lumit_core::fx::lens::LensSource>],
    ) -> Vec<Option<(u64, String)>> {
        use lumit_core::fx::{lens::LensSource, lens_flare::grid::lens_text_hash};
        files
            .iter()
            .map(|slot| {
                let text = match slot.as_ref()? {
                    LensSource::Text(text) => text.clone(),
                    LensSource::File(path) => std::fs::read_to_string(path).ok()?,
                };
                Some((lens_text_hash(&text), text))
            })
            .collect()
    }

    /// Turn a layer's ordered `colour_tables` into the parallel `tables` list
    /// `run_ops` binds (docs/08 §3.11): each `Some(path)` is parsed and
    /// uploaded once — cached by path *and* last-modified time, bounded and
    /// LRU-evicted (docs/impl/lut.md §4) — and a 1D or unreadable/absent
    /// file yields a `None` slot (a labelled no-op, never a fault). The output
    /// is 1:1 and in order with `files`, so the k-th slot lines up with the
    /// k-th `lut` op.
    pub(super) fn load_tables(
        &self,
        files: &[Option<crate::colour::TableRequest>],
    ) -> Vec<Option<crate::fxops::ColourTable>> {
        use crate::colour::TableRequest;
        use crate::fxops::ColourTable;
        let mut cache = self.lut_cache.borrow_mut();
        files
            .iter()
            .map(|slot| match slot.as_ref()? {
                TableRequest::Cube(path) => {
                    cache.get_or_load(&self.ctx, path).map(ColourTable::Cube)
                }
                TableRequest::Ocio(request) => cache
                    .get_or_bake(&self.ctx, self.engine, request, self.colour_config)
                    .map(ColourTable::Ocio),
            })
            .collect()
    }

    /// One planes-tier plane as a texture at the working raster `(w, h)`.
    ///
    /// Two steps, and they are memoised differently on purpose. The **upload**
    /// is per (instance, source frame), because the bytes do not move while a
    /// plane is being watched. The **resample** is per frame, because the
    /// working raster moves with the preview tier, and it goes through
    /// [`crate::fxops::layer_input::render_layer_input`] - the one helper the preview and
    /// export paths both stretch a picture to a working raster with, so a plane
    /// lands on the same pixel grid in the viewport and the file.
    ///
    /// A plane is at the **model's** own raster, a few hundred pixels on the
    /// long side, so this is a real resample and not the crop-and-pad
    /// `fit_centred` does: a sixteen-pixel plane centred in a frame would be a
    /// small square of depth in a sea of nothing.
    pub(super) fn plane_texture(
        &self,
        p: &crate::draw::PlaneDraw,
        w: u32,
        h: u32,
    ) -> wgpu::Texture {
        let uploaded = self.upload_plane(p);
        if let Some(place) = &p.place {
            return self.baked_texture(&uploaded, place, w, h);
        }
        crate::fxops::layer_input::render_layer_input(
            self.compositor,
            &self.ctx,
            w,
            h,
            &uploaded,
            true,
            p.width as f32,
            p.height as f32,
        )
    }

    pub(super) fn baked_texture(
        &self,
        baked: &wgpu::Texture,
        place: &crate::placement::BakedPlace,
        w: u32,
        h: u32,
    ) -> wgpu::Texture {
        let laid = place.lay(self.compositor, &self.ctx, baked);
        let size = (laid.width(), laid.height());
        if size == (w, h) {
            return laid;
        }
        crate::fxops::layer_input::render_layer_input(
            self.compositor,
            &self.ctx,
            w,
            h,
            &laid,
            true,
            size.0 as f32,
            size.1 as f32,
        )
    }

    /// One planes-tier plane uploaded at its own raster, once per (instance,
    /// source frame) and handed back on every later frame drawn through it
    /// (docs/impl/addons.md §6.1).
    ///
    /// Grey into all four channels, the same shape a roto matte takes and for
    /// the same reason: `set_matte` reads the luminance of whichever channel it
    /// is told to, so the plane reads correctly whichever way it is asked. The
    /// numbers are a reading and not colour, so no transfer function is applied
    /// to them.
    pub(super) fn upload_plane(&self, p: &crate::draw::PlaneDraw) -> wgpu::Texture {
        self.fx_cache
            .borrow_mut()
            .plane(p.instance, p.source_frame, p.content, || {
                let n = (p.width as usize) * (p.height as usize);
                let mut halfs = Vec::with_capacity(n * 4);
                match p.kind {
                    crate::planes::PlaneKind::Depth => {
                        for i in 0..n {
                            let low = p.data.get(i * 2).copied().unwrap_or(0);
                            let high = p.data.get(i * 2 + 1).copied().unwrap_or(0);
                            let v =
                                f32::from(u16::from_le_bytes([low, high])) / f32::from(u16::MAX);
                            let bits = lumit_gpu::fx::common::f16_bits(v);
                            halfs.extend_from_slice(&[bits, bits, bits, bits]);
                        }
                    }
                    crate::planes::PlaneKind::Matte => {
                        // The same 256-entry table `upload_roto_matte` builds:
                        // a gray8 byte straight to the fp16 bits the texture
                        // holds, with no full-plane f32 temporary in between.
                        let mut table = [0u16; 256];
                        for (v, bits) in table.iter_mut().enumerate() {
                            *bits = lumit_gpu::fx::common::f16_bits(v as f32 / 255.0);
                        }
                        for i in 0..n {
                            let bits = table[usize::from(p.data.get(i).copied().unwrap_or(0))];
                            halfs.extend_from_slice(&[bits, bits, bits, bits]);
                        }
                    }
                }
                lumit_gpu::fx::common::upload_linear_f16(&self.ctx, &halfs, p.width, p.height)
            })
    }

    /// A baked picture - a roto matte, a plane - laid into a node graph's frame
    /// where the footage it was made from is laid.
    ///
    /// On a layer the stack runs on the layer's own raster, so a matte of the
    /// file lines up with the file by construction. A box runs on the graph's
    /// frame, and the file's picture is in it wherever its Read put it: centred
    /// at its natural size. So the baked picture is stretched to that size and
    /// set down at that place, and everything outside it reads nothing.
    ///
    /// `size` is the baked picture's own raster: the file's for a roto matte,
    /// and the model's for a plane, which is a few hundred pixels on the long
    /// side whatever the file is.
    pub(super) fn lay_as_read(
        &self,
        baked: &wgpu::Texture,
        size: (u32, u32),
        read: &CompLayerDraw,
        w: u32,
        h: u32,
        scale: f32,
    ) -> wgpu::Texture {
        let (bw, bh) = (size.0.max(1) as f32, size.1.max(1) as f32);
        self.compositor.composite_with_camera(
            &self.ctx,
            w,
            h,
            [0.0, 0.0, 0.0, 0.0],
            &[lumit_gpu::composite::CompositeLayer {
                texture: baked,
                size: (bw, bh),
                position: (read.position.0 * scale, read.position.1 * scale),
                anchor: (bw * 0.5, bh * 0.5),
                scale: (
                    read.natural_size.0 * scale / bw * 100.0,
                    read.natural_size.1 * scale / bh * 100.0,
                ),
                rotation_deg: 0.0,
                // Full opacity: a matte is read as a number, never dimmed.
                opacity: 100.0,
                matte: None,
                blend: lumit_gpu::composite::Blend::Normal,
                z: 0.0,
                rotation_x_deg: 0.0,
                rotation_y_deg: 0.0,
                three_d: false,
                layer_mask: None,
                pre: None,
                premultiplied: true,
            }],
            None,
        )
    }

    /// Render a layer's layer-input slots (docs/impl/layer-input.md §2) — the
    /// depth passes of its `dof` effects, the matte sources of its Lens
    /// flares. Each [`LayerInputDraw::Layer`] (the referenced layer's source
    /// pixels) is uploaded, linearised and resampled into the effect's
    /// working raster `(w, h)` through the shared
    /// [`crate::fxops::layer_input::render_layer_input`], so the parallel list handed to
    /// `run_ops` is 1:1 with the stack's ops and aligned with the layer
    /// texture the kernel reads. Export renders these identically.
    ///
    /// One op's whole list of pictures, each rendered as it would be alone and
    /// with its own size kept beside it.
    pub(super) fn several(
        &self,
        list: &[LayerInputDraw],
        w: u32,
        h: u32,
        of: (f32, f32),
        below: Option<super::layer_inputs::Behind<'_>>,
    ) -> crate::fxops::LayerInput {
        use crate::fxops::LayerInput;
        let ground = below.and_then(|b| b.ground);
        let moment = |slot: &LayerInputDraw| match slot {
            LayerInputDraw::Layer(d) if d.moment => {
                Some(self.kept_moment(d, (w, h), (of, ground), || {
                    self.render_layer_inputs(std::slice::from_ref(slot), w, h, of, below)
                        .pop()
                        .unwrap_or(LayerInput::Absent)
                }))
            }
            LayerInputDraw::Absent => Some(LayerInput::Absent),
            _ => None,
        };
        let moments: Option<Vec<LayerInput>> = list.iter().map(moment).collect();
        LayerInput::Several(
            moments
                .unwrap_or_else(|| self.render_layer_inputs(list, w, h, of, below))
                .into_iter()
                .zip(list.iter().map(LayerInputDraw::size))
                .collect(),
        )
    }

    /// Clone to points' list for a stream that was only made during the
    /// render: the builder is asked for the pictures now that the stream
    /// holds `points` points, and they are rendered like any other list.
    /// Absent where `slot` is not such a list or nobody can make one.
    pub(super) fn late_clones(
        &self,
        slot: Option<&LayerInputDraw>,
        points: usize,
        w: u32,
        h: u32,
        of: (f32, f32),
    ) -> crate::fxops::LayerInput {
        match (slot, self.late_clones) {
            (Some(LayerInputDraw::Late(spec)), Some(make)) => {
                self.several(&make(spec, points), w, h, of, None)
            }
            _ => crate::fxops::LayerInput::Absent,
        }
    }
}
