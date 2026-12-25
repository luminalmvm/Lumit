//! Per-layer motion blur: one layer drawn at its sub-frame placements and
//! averaged (docs/06 §4).

use super::{
    scaled_size, Blend, CompositeLayer, Compositor, LayerUniform, MbSample, PIECE_CORNERS,
};
use crate::GpuContext;
use glam::Mat4;

fn placement_bounds(matrix: Mat4, width: u32, height: u32, three_d: bool) -> Option<[u32; 4]> {
    let [x, y, _, origin] = matrix.to_cols_array_2d();
    if three_d || x[3] != 0.0 || y[3] != 0.0 || origin[3] != 1.0 || !matrix.is_finite() {
        return Some([0, 0, width, height]);
    }
    let range = |a: f32, b: f32, center: f32, pixels: u32| {
        let (a, b, center) = (f64::from(a), f64::from(b), f64::from(center));
        let half = f64::from(pixels) * 0.5;
        let margin =
            1.0 + half * (a.abs() + b.abs() + center.abs()) * f64::from(f32::EPSILON) * 4.0;
        let first = ((center + a.min(0.0) + b.min(0.0) + 1.0) * half - margin).floor();
        let last = ((center + a.max(0.0) + b.max(0.0) + 1.0) * half + margin).ceil();
        let clamp = |edge: f64| edge.clamp(0.0, f64::from(pixels)) as u32;
        (clamp(first), clamp(last))
    };
    let (left, right) = range(x[0], y[0], origin[0], width);
    let (top, bottom) = range(-x[1], -y[1], -origin[1], height);
    (left < right && top < bottom).then_some([left, top, right, bottom])
}

impl Compositor {
    /// The premultiplied average of one layer drawn at N sub-frame placements —
    /// the per-layer motion-blur smear (docs/06 §4).
    ///
    /// The SAME `texture` is composited at each [`MbSample`] placement into a
    /// fresh transparent comp-sized target with a pure-additive blend (BOTH
    /// colour and alpha add) at weight `1/N`, so the target holds
    /// `(1/N)·Σ premul(sample_k)` — the arithmetic mean of the premultiplied
    /// sub-frame images. A static layer (every placement equal) averages back
    /// to itself, alpha and all; a moving one smears, its coverage translucent
    /// in proportion to how much of the shutter each pixel was covered.
    ///
    /// `three_d`, `pre` and `camera` place every sub-copy exactly as the
    /// layer's own draw would be placed, a sample's own `pre` standing in for
    /// the layer's when its parents or the camera move. The caller composites the returned comp-sized texture 1:1
    /// (identity placement, `size = (width, height)`) carrying the layer's real
    /// blend, opacity, matte and mask, so those apply once to the averaged
    /// image, never per sub-copy.
    ///
    /// This is the single helper both the preview and the export path call, so
    /// per-layer motion blur is identical between them. An empty
    /// `samples` returns a transparent frame (the caller only invokes this with
    /// a non-empty set, so that is a defensive no-op, never a panic).
    ///
    /// `render_scale` splits logical from actual exactly as
    /// [`Self::composite_seeded`] does: placements stay in LOGICAL comp
    /// pixels, the smear target and fp32 accumulators take the ACTUAL
    /// [`scaled_size`] dims. Export passes 1.0.
    ///
    /// `aa_samples` is the project's anti-aliasing count, and it must be the
    /// same one the composite is drawn at: each sub-frame placement is a quad
    /// placed exactly as the layer's own draw would be, so an anti-aliased
    /// composite with an aliased smear would show the seam on every blurring
    /// layer (docs/impl/anti-aliasing.md, trap 4). The fp32 add and resolve
    /// passes are full-frame with no geometry of their own and stay
    /// single-sample, reading the resolved placement.
    #[allow(clippy::too_many_arguments)]
    pub fn motion_blur_average(
        &self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        texture: &wgpu::Texture,
        premultiplied: bool,
        size: (f32, f32),
        samples: &[MbSample],
        three_d: bool,
        pre: Option<[[f32; 4]; 4]>,
        camera: Option<Mat4>,
        render_scale: f32,
        aa_samples: u32,
        gas: Option<&crate::fx::cloud::Gas>,
    ) -> wgpu::Texture {
        let (tw, th) = scaled_size(width, height, render_scale);
        let target = ctx.make_texture(&wgpu::TextureDescriptor {
            label: Some("mb-average"),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ctx.working(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        // Equal weights sum to 1: N copies each contributing 1/N. The weight is
        // NOT baked into the placement (which renders at full alpha into the
        // fp16 temp) — it is applied in f32 by the add pass, so a static layer
        // stays bit-exact (docs/06 §4).
        let weight_frac = if samples.is_empty() {
            0.0
        } else {
            1.0 / samples.len() as f32
        };
        // Every copy's uniform in one buffer, each at its own offset, read
        // through one bind group. A bind group per copy held one of the
        // driver's few sampler slots each until the frame was done, and a
        // frame of fast layers ran out of them.
        let one = std::mem::size_of::<LayerUniform>() as u64;
        let stride = wgpu::util::align_to(
            one,
            u64::from(ctx.device.limits().min_uniform_buffer_offset_alignment),
        );
        let mut bytes = vec![0u8; (stride * samples.len().max(1) as u64) as usize];
        let mut offsets = Vec::with_capacity(samples.len());
        let mut bounds: Option<[u32; 4]> = None;
        for (i, s) in samples.iter().enumerate() {
            let layer = CompositeLayer {
                texture,
                size,
                position: s.position,
                anchor: s.anchor,
                scale: s.scale,
                rotation_deg: s.rotation_deg,
                opacity: 100.0,
                matte: None,
                blend: Blend::Add,
                z: s.z,
                rotation_x_deg: s.rotation_x_deg,
                rotation_y_deg: s.rotation_y_deg,
                three_d,
                layer_mask: None,
                pre: s.pre.or(pre),
                premultiplied,
            };
            let matrix = layer.matrix(width as f32, height as f32, camera.as_ref(), None);
            let visible = placement_bounds(matrix, tw, th, three_d);
            offsets.push(visible.map(|_| (i as u64 * stride) as u32));
            let Some([l, t, r, b]) = visible else {
                continue;
            };
            bounds = Some(bounds.map_or([l, t, r, b], |[left, top, right, bottom]| {
                [l.min(left), t.min(top), r.max(right), b.max(bottom)]
            }));
            let uniform = LayerUniform {
                matrix: matrix.to_cols_array_2d(),
                // No matte on a sub-copy: the layer's matte applies to the
                // averaged result at the caller's 1:1 composite. Full alpha —
                // the 1/N weight is applied later, in f32, by the add pass.
                params: [1.0, 0.0, 0.0, 0.0],
                target: [tw as f32, th as f32, -1.0, f32::from(premultiplied)],
                cut: [0.0; 4],
                piece: [[0.0; 4]; PIECE_CORNERS / 2],
            };
            bytes[i * stride as usize..][..one as usize]
                .copy_from_slice(bytemuck::bytes_of(&uniform));
        }
        let Some([left, top, right, bottom]) = bounds else {
            let _ = ctx
                .encoder("mb-empty")
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mb-empty"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            return target;
        };
        let clipped = [left, top, right, bottom] != [0, 0, tw, th];
        let width_on_screen = right - left;
        let height_on_screen = bottom - top;
        let src_view = texture.create_view(&Default::default());
        let white_view = self.white.create_view(&Default::default());
        let black_view = self.black.create_view(&Default::default());
        let uniforms = wgpu::util::DeviceExt::create_buffer_init(
            &ctx.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("mb-sample-uniforms"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mb-sample"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &uniforms,
                        offset: 0,
                        size: wgpu::BufferSize::new(one),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&black_view),
                },
            ],
        });
        // fp32 accumulation (docs/06 §4). Additive blend into an fp16 target
        // drifts a LSB on a static layer's edges; fp32 blend into a render
        // target is unavailable, and each placement is a transformed (partial)
        // quad, so the accumulate() full-frame ping-pong can't apply. Instead:
        // render each placement into a cleared fp16 temp (0 outside its quad),
        // add that temp into an fp32 running sum full-frame, and resolve once.
        let [accum_a, accum_b, temp] = self.mb_scratch(ctx, tw, th);
        let temp_view = temp.create_view(&Default::default());
        // Trap 4: the placement quads are geometry, so they get the same
        // multisample treatment the composite does, resolving into `temp` —
        // which is what the fp32 add pass then reads, single-sample as ever.
        let aa_samples = aa_samples.max(1);
        // The composite's kept attachment when the shapes agree: every
        // placement clears it before drawing.
        let temp_msaa = (aa_samples > 1).then(|| {
            ctx.scratch.get(
                ctx,
                &super::attachments::target("mb-temp-msaa", tw, th, aa_samples, mb_temp_format(ctx)),
            )
        });
        let temp_msaa_view = temp_msaa
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        let format = mb_temp_format(ctx);
        let pipelines = self.pipelines_in(ctx, aa_samples, format, None);
        let gassed = gas.map(|g| (self.gas_set_in(ctx, aa_samples, format, None, g), g));
        let a_view = accum_a.create_view(&Default::default());
        let b_view = accum_b.create_view(&Default::default());

        // Identity full-frame placement for the add and resolve passes.
        let ident_matrix = self.full_frame_matrix(width, height, None);
        // Full-frame uniform for the add/resolve passes; `px` is the add weight
        // (1/N), applied in f32 by fs_add_f32 (fs_copy_f32 ignores it).
        let full_uniform = |px: f32| {
            let u = LayerUniform {
                matrix: ident_matrix,
                params: [px, 0.0, 0.0, 0.0],
                target: [tw as f32, th as f32, -1.0, 0.0],
                cut: [0.0; 4],
                piece: [[0.0; 4]; PIECE_CORNERS / 2],
            };
            wgpu::util::DeviceExt::create_buffer_init(
                &ctx.device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("mb-fullframe-uniform"),
                    contents: bytemuck::bytes_of(&u),
                    usage: wgpu::BufferUsages::UNIFORM,
                },
            )
        };

        // The add pass reads the temp and one side of the running sum, so two
        // bind groups serve every batch, one for each side.
        let ubuf = full_uniform(weight_frac);
        let add_bind = |prev_view: &wgpu::TextureView| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mb-add"),
                layout: &self.accum_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&temp_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: ubuf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(prev_view),
                    },
                ],
            })
        };
        let (add_from_a, add_from_b) = (add_bind(&a_view), add_bind(&b_view));
        let mut encoder = ctx.encoder("mb-average");
        // The running sum starts at zero.
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mb-accum-clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &a_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });

        let mut prev_is_a = true;
        // A few placements are summed into the temp at a time, so a fast
        // layer drawn a hundred times does not pay a full-frame add for each.
        // Four keep the half-float sum within a tenth of a percent.
        for batch in offsets.chunks(4) {
            if batch.iter().all(Option::is_none) {
                continue;
            }
            // Sum these placements into a cleared temp: premul(source) where
            // each quad falls, 0 elsewhere.
            {
                let (draw_view, resolve) = match &temp_msaa_view {
                    Some(ms) => (ms, Some(&temp_view)),
                    None => (&temp_view, None),
                };
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mb-placement"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: draw_view,
                        resolve_target: resolve,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                if clipped {
                    rp.set_scissor_rect(left, top, width_on_screen, height_on_screen);
                }
                rp.set_pipeline(
                    gassed
                        .as_ref()
                        .map_or(&pipelines.plus, |(set, _)| &set.plus),
                );
                if let Some((_, g)) = &gassed {
                    rp.set_bind_group(1, &g.whole, &[]);
                }
                for &offset in batch.iter().flatten() {
                    rp.set_bind_group(0, &bind, &[offset]);
                    rp.draw(0..6, 0..1);
                }
            }
            // Add the temp into the fp32 running sum (whole frame at once).
            let (add_bind, next_view) = if prev_is_a {
                (&add_from_a, &b_view)
            } else {
                (&add_from_b, &a_view)
            };
            {
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mb-add"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: next_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                if clipped {
                    rp.set_scissor_rect(left, top, width_on_screen, height_on_screen);
                }
                rp.set_pipeline(&self.pipeline_add_f32);
                rp.set_bind_group(0, add_bind, &[]);
                rp.draw(0..6, 0..1);
            }
            prev_is_a = !prev_is_a;
        }

        // Resolve the fp32 sum (in accum_a when the next write would target it)
        // back to the working format.
        let sum_view = if prev_is_a { &a_view } else { &b_view };
        let rbuf = full_uniform(1.0);
        let copy_bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mb-resolve"),
            layout: &self.accum_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: rbuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(sum_view),
                },
            ],
        });
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mb-resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if clipped {
                rp.set_scissor_rect(left, top, width_on_screen, height_on_screen);
            }
            rp.set_pipeline(&self.accum_copy(ctx));
            rp.set_bind_group(0, &copy_bind, &[]);
            rp.draw(0..6, 0..1);
        }
        drop(encoder);
        drop((uniforms, ubuf, rbuf));
        if let Some(msaa) = temp_msaa {
            ctx.scratch.put(ctx, msaa);
        }
        self.keep_mb_scratch(ctx, [accum_a, accum_b, temp]);
        target
    }

    /// The scratch kept by the last blurring layer when it has this size, or
    /// a new set: the two halves of the fp32 running sum, and the temp each
    /// batch of placements is drawn into. Each is cleared before it is read,
    /// so what it held last time never shows.
    fn mb_scratch(&self, ctx: &GpuContext, tw: u32, th: u32) -> [wgpu::Texture; 3] {
        let kept = self.mb_kept.lock().ok().and_then(|mut k| k.take());
        if let Some((kept, _)) = kept {
            let [a, _, temp] = &kept;
            if (a.width(), a.height(), temp.format()) == (tw, th, mb_temp_format(ctx)) {
                return kept;
            }
        }
        self.make_mb_scratch(ctx, tw, th)
    }

    fn make_mb_scratch(&self, ctx: &GpuContext, tw: u32, th: u32) -> [wgpu::Texture; 3] {
        let make = |label: &str, format: wgpu::TextureFormat| {
            ctx.make_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: tw,
                    height: th,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        [
            make("mb-accum-a", wgpu::TextureFormat::Rgba32Float),
            make("mb-accum-b", wgpu::TextureFormat::Rgba32Float),
            make("mb-temp", mb_temp_format(ctx)),
        ]
    }

    /// Hold the scratch for the next blurring layer, if the ledger has room
    /// for it. Otherwise it goes. Made new for every layer, a frame of a
    /// hundred fast layers held a hundred sets until the card was done with
    /// the frame.
    fn keep_mb_scratch(&self, ctx: &GpuContext, scratch: [wgpu::Texture; 3]) {
        let bytes = scratch
            .iter()
            .map(|t| crate::texture_bytes(t.format(), t.width(), t.height()))
            .sum();
        let held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        if held.is_none() && !ctx.in_frame() {
            return;
        }
        if let Ok(mut k) = self.mb_kept.lock() {
            *k = Some((scratch, held));
        }
    }
}

fn mb_temp_format(ctx: &GpuContext) -> wgpu::TextureFormat {
    match ctx.working() {
        wgpu::TextureFormat::Rgba8Unorm => crate::WORKING_FORMAT,
        format => format,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_bright_moving_layer_keeps_its_light_and_coverage_at_every_depth() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let bright: Vec<u8> = [4.0f32, 4.0, 4.0, 1.0]
            .repeat(16)
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let bright = ctx.colour().upload_float_frame(&ctx, &bright, 4, 4);
        let smear = |step: f32| {
            let samples: Vec<MbSample> = (0..8u8)
                .map(|k| MbSample {
                    position: (f32::from(k) * step, 0.0),
                    anchor: (0.0, 0.0),
                    scale: (100.0, 100.0),
                    rotation_deg: 0.0,
                    z: 0.0,
                    rotation_x_deg: 0.0,
                    rotation_y_deg: 0.0,
                    pre: None,
                })
                .collect();
            let blurred = ctx.compositor().motion_blur_average(
                &ctx,
                32,
                4,
                &bright,
                false,
                (4.0, 4.0),
                &samples,
                false,
                None,
                None,
                1.0,
                1,
                None,
            );
            let px = ctx.colour().readback_linear_f32(&ctx, &blurred).unwrap();
            let at = (32 + 1) * 4;
            (px[at].min(1.0), px[at + 3])
        };
        let near = |(light, alpha): (f32, f32), (l, a): (f32, f32)| {
            (light - l).abs() < 0.01 && (alpha - a).abs() < 0.01
        };
        let mut wrong = Vec::new();
        for bits in [16, 8, 32] {
            ctx.set_working_bits(bits);
            for (step, expected) in [(4.0, (0.5, 0.125)), (0.0, (1.0, 1.0))] {
                let got = smear(step);
                if !near(got, expected) {
                    wrong.push((bits, step, got, expected));
                }
            }
        }
        assert!(wrong.is_empty(), "bits, step, got, expected: {wrong:?}");
    }
}
