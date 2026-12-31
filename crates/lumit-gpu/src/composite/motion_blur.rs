//! Per-layer motion blur: one layer drawn at its sub-frame placements and
//! averaged (docs/06 §4).

use super::gas_soft::Front;
use super::pipelines::SCRATCH_KEPT;
use super::{scaled_size, Blend, CompositeLayer, Compositor, LayerUniform, MbSample, Region};
use crate::GpuContext;
use glam::{vec2, vec4, Mat4, Vec2, Vec4};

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
    /// the layer's when its parents or the camera move. `mask` is in the layer's
    /// own space, so it moves with every sub-copy. The caller composites the
    /// returned texture 1:1 over the [`Region`] it covers, carrying the layer's
    /// real blend, opacity and matte, so those apply once to the averaged image.
    ///
    /// This is the single helper both the preview and the export path call, so
    /// per-layer motion blur is identical between them. An empty
    /// `samples` returns a transparent frame (the caller only invokes this with
    /// a non-empty set, so that is a defensive no-op, never a panic).
    ///
    /// `render_scale` splits logical from actual exactly as
    /// [`Self::composite_seeded`] does: placements stay in LOGICAL comp
    /// pixels, the smear target and fp32 accumulators take the ACTUAL
    /// pixels of the part of the comp the layer crosses. Export passes 1.0.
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
        mask: Option<&wgpu::Texture>,
    ) -> (wgpu::Texture, Region) {
        let full = scaled_size(width, height, render_scale);
        let copy = |s: &MbSample| CompositeLayer {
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
        let (width, height) = (width as f32, height as f32);
        let places = samples
            .iter()
            .map(|s| copy(s).matrix(width, height, camera.as_ref(), None));
        let part @ [x0, y0, x1, y1] = crossed(places, full);
        let (tw, th) = (x1 - x0, y1 - y0);
        let (dx, dy) = (width / full.0 as f32, height / full.1 as f32);
        let region = Region {
            x: x0 as f32 * dx,
            y: y0 as f32 * dy,
            w: tw as f32 * dx,
            h: th as f32 * dy,
        };
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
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
        let src_view = texture.create_view(&Default::default());
        let white_view = self.white.create_view(&Default::default());
        let black_view = self.black.create_view(&Default::default());
        let mask_view = mask.unwrap_or(&self.white).create_view(&Default::default());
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
        for (i, s) in samples.iter().enumerate() {
            let uniform = LayerUniform {
                matrix: copy(s)
                    .matrix(width, height, camera.as_ref(), Some(region))
                    .to_cols_array_2d(),
                // No matte on a sub-copy: the layer's matte applies to the
                // averaged result at the caller's 1:1 composite. Full alpha —
                // the 1/N weight is applied later, in f32, by the add pass.
                params: [1.0, 0.0, 0.0, 0.0],
                target: [tw as f32, th as f32, -1.0, f32::from(premultiplied)],
                cut: [0.0, 0.0, 0.0, crate::same_read::kind(texture.format())],
                origin: [x0 as f32, y0 as f32, 0.0, 0.0],
                ..Default::default()
            };
            bytes[i * stride as usize..][..one as usize]
                .copy_from_slice(bytemuck::bytes_of(&uniform));
        }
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
                    resource: wgpu::BindingResource::TextureView(&mask_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&black_view),
                },
            ],
        });
        let offsets: Vec<u32> = (0..samples.len())
            .map(|i| (i as u64 * stride) as u32)
            .collect();

        // fp32 accumulation (docs/06 §4). Additive blend into an fp16 target
        // drifts a LSB on a static layer's edges; fp32 blend into a render
        // target is unavailable, and each placement is a transformed (partial)
        // quad, so the accumulate() full-frame ping-pong can't apply. Instead:
        // render each placement into a cleared fp16 temp (0 outside its quad),
        // add that temp into an fp32 running sum full-frame, and resolve once.
        //
        // A Mac adds into fp32 with the blend itself, so there every placement
        // goes straight into the sum in one pass.
        let one_pass = cfg!(target_os = "macos")
            && ctx
                .device
                .features()
                .contains(wgpu::Features::FLOAT32_FILTERABLE);
        let format = if one_pass {
            wgpu::TextureFormat::Rgba32Float
        } else {
            mb_temp_format(ctx)
        };
        // Trap 4: the placement quads are geometry, so they get the same
        // multisample treatment the composite does, resolving into `temp` —
        // which is what the fp32 add pass then reads, single-sample as ever.
        let aa_samples = aa_samples.max(1);
        // The composite's kept attachment when the shapes agree: every
        // placement clears it before drawing.
        let sum_desc = wgpu::TextureDescriptor {
            label: Some("mb-sum"),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let temp_msaa = (aa_samples > 1).then(|| {
            ctx.scratch.get(
                ctx,
                &wgpu::TextureDescriptor {
                    label: Some("mb-temp-msaa"),
                    sample_count: aa_samples,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    ..sum_desc.clone()
                },
            )
        });
        let temp_msaa_view = temp_msaa
            .as_ref()
            .map(|t| t.create_view(&Default::default()));
        let pipelines = self.pipelines_in(ctx, aa_samples, format, None);
        let gassed = gas.map(|g| (self.gas_set_in(ctx, aa_samples, format, None, g), g));

        // Identity full-frame placement for the add and resolve passes.
        let ident_matrix = self.full_frame_matrix(tw, th, None);
        // Full-frame uniform for the add/resolve passes; `px` is the add weight
        // (1/N), applied in f32 by fs_add_f32 (fs_copy_f32 ignores it).
        let full_uniform = |px: f32| {
            let u = LayerUniform {
                matrix: ident_matrix,
                params: [px, 0.0, 0.0, 0.0],
                target: [tw as f32, th as f32, -1.0, 0.0],
                ..Default::default()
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

        let middle = samples.get(samples.len() / 2).map(|s| {
            let place = copy(s).matrix(width, height, camera.as_ref(), None);
            place.to_cols_array_2d()
        });
        let soft = gas.filter(|g| g.ahead()).zip(middle.as_ref());
        let soft =
            soft.map(|(g, m)| self.gas_front(ctx, g, &g.whole, full, Front::Moving(m, part)));
        let place = |mut encoder, into: &wgpu::TextureView, batch: &[u32]| {
            let tiles = self.gas_tiles(ctx, (tw, th), gas, batch.len());
            for (n, &[x, y, w, h]) in tiles.iter().enumerate() {
                if n > 0 {
                    drop(encoder);
                    ctx.flush();
                    encoder = ctx.encoder("mb-average");
                }
                let last = n + 1 == tiles.len();
                let (view, resolve_target) = match &temp_msaa_view {
                    Some(ms) => (ms, last.then_some(into)),
                    None => (into, None),
                };
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("mb-placement"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target,
                        ops: wgpu::Operations {
                            load: if n == 0 {
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                            } else {
                                wgpu::LoadOp::Load
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                rp.set_scissor_rect(x, y, w, h);
                rp.set_pipeline(
                    gassed
                        .as_ref()
                        .map_or(&pipelines.plus, |(set, _)| &set.plus),
                );
                if let Some((_, g)) = &gassed {
                    rp.set_bind_group(1, soft.as_ref().unwrap_or(&g.whole), &[]);
                }
                for &offset in batch {
                    rp.set_bind_group(0, &bind, &[offset]);
                    rp.draw(0..6, 0..1);
                }
            }
            encoder
        };
        let mut encoder = ctx.encoder("mb-average");
        let (sum, spare, weight) = if one_pass {
            let sum = ctx.scratch.get(ctx, &sum_desc);
            encoder = place(encoder, &sum.create_view(&Default::default()), &offsets);
            (Some(sum), None, weight_frac)
        } else {
            let [accum_a, accum_b, temp] = self.mb_scratch(ctx, tw, th);
            let temp_view = temp.create_view(&Default::default());
            let a_view = accum_a.create_view(&Default::default());
            let b_view = accum_b.create_view(&Default::default());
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
                encoder = place(encoder, &temp_view, batch);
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
                    rp.set_pipeline(&self.pipeline_add_f32);
                    rp.set_bind_group(0, add_bind, &[]);
                    rp.draw(0..6, 0..1);
                }
                prev_is_a = !prev_is_a;
            }

            let (sum, other) = if prev_is_a {
                (accum_a, accum_b)
            } else {
                (accum_b, accum_a)
            };
            (None, Some([sum, other, temp]), 1.0)
        };
        // Resolve the fp32 sum back to the working format.
        let sum_view = if let Some(texture) = sum.as_deref() {
            texture.create_view(&Default::default())
        } else if let Some([texture, ..]) = spare.as_ref() {
            texture.create_view(&Default::default())
        } else {
            return (target, region);
        };
        let rbuf = full_uniform(weight);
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
                    resource: wgpu::BindingResource::TextureView(&sum_view),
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
            rp.set_pipeline(&self.accum_copy(ctx));
            rp.set_bind_group(0, &copy_bind, &[]);
            rp.draw(0..6, 0..1);
        }
        drop(encoder);
        if let Some(msaa) = temp_msaa {
            ctx.scratch.put(ctx, msaa);
        }
        if let Some(tex) = sum {
            ctx.scratch.put(ctx, tex);
        }
        if let Some(textures) = spare {
            self.keep_mb_scratch(ctx, textures);
        }
        (target, region)
    }

    /// The scratch kept by an earlier blurring layer of this size, or a new
    /// set: the two halves of the fp32 running sum, and the temp each batch of
    /// placements is drawn into. Each is cleared before it is read, so what it
    /// held last time never shows.
    fn mb_scratch(&self, ctx: &GpuContext, tw: u32, th: u32) -> [wgpu::Texture; 3] {
        let kept = self.mb_kept.lock().ok().and_then(|mut k| {
            let at = k.iter().position(|([a, _, temp], _)| {
                (a.width(), a.height(), temp.format()) == (tw, th, mb_temp_format(ctx))
            })?;
            Some(k.remove(at).0)
        });
        if let Some(kept) = kept {
            return kept;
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
        let Ok(mut kept) = self.mb_kept.lock() else {
            return;
        };
        while kept.len() >= SCRATCH_KEPT {
            kept.remove(0);
        }
        let mut held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        if held.is_none() && !kept.is_empty() {
            kept.clear();
            held = ctx.ledger().reserve(lumit_budget::Tier::Vram, bytes).ok();
        }
        if held.is_some() || ctx.in_frame() {
            kept.push((scratch, held));
        }
    }
}

fn mb_temp_format(ctx: &GpuContext) -> wgpu::TextureFormat {
    match ctx.working() {
        wgpu::TextureFormat::Rgba8Unorm => crate::WORKING_FORMAT,
        format => format,
    }
}

const STEP: u32 = 128;
const NEAR: f32 = 1e-3;

/// The pixels of a `full` target that any of `places` draws in, out to the next
/// [`STEP`] so a moving layer's targets keep their size from frame to frame.
fn crossed(places: impl Iterator<Item = Mat4>, full: (u32, u32)) -> [u32; 4] {
    let whole = [0, 0, full.0, full.1];
    let size = vec2(full.0 as f32, full.1 as f32);
    let shown = |p: Vec4| (vec2(p.x, -p.y) / p.w + 1.0) * 0.5 * size;
    let none = (Vec2::MAX, Vec2::MIN);
    let with = |(lo, hi): (Vec2, Vec2), at: Vec2| (lo.min(at), hi.max(at));
    let (mut lo, mut hi) = none;
    for place in places {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
            .map(|(x, y)| place * vec4(x, y, 0.0, 1.0));
        let cuts = (0..4).filter_map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            let split = (a.w < NEAR) != (b.w < NEAR);
            split.then(|| shown(a.lerp(b, (NEAR - a.w) / (b.w - a.w))))
        });
        let cut = cuts.fold(none, with);
        let through = cut.0.cmple(size).all() && cut.1.cmpge(Vec2::ZERO).all();
        let ahead = corners.iter().filter(|c| c.w >= NEAR).map(|c| shown(*c));
        let seen = ahead.fold(cut, with);
        if through || corners.iter().any(|c| !c.is_finite()) {
            return whole;
        }
        (lo, hi) = (lo.min(seen.0), hi.max(seen.1));
    }
    let span = |i: usize, most: u32| {
        let from = (lo[i] - 2.0).clamp(0.0, (most - 1) as f32) as u32 / STEP * STEP;
        let to = (hi[i] + 2.0).clamp(0.0, most as f32).ceil() as u32;
        (from, to.max(from + 1).next_multiple_of(STEP).min(most))
    };
    let ((x0, x1), (y0, y1)) = (span(0, full.0), span(1, full.1));
    [x0, y0, x1, y1]
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::composite::camera_matrix;
    use glam::{vec3, Vec3};

    const FULL: (u32, u32) = (1024, 768);

    fn placed(corner: Vec3, along: Vec3, down: Vec3) -> Mat4 {
        let (w, h) = (FULL.0 as f32, FULL.1 as f32);
        let eye = (w / 2.0, h / 2.0, 0.0);
        Mat4::from_translation(vec3(-1.0, 1.0, 0.0))
            * Mat4::from_scale(vec3(2.0 / w, -2.0 / h, 0.0))
            * camera_matrix(w, h, 1000.0, eye, (0.0, 0.0, 0.0))
            * Mat4::from_cols(
                along.extend(0.0),
                down.extend(0.0),
                Vec4::ZERO,
                corner.extend(1.0),
            )
    }

    #[test]
    fn a_wall_running_past_the_camera_keeps_only_its_own_side() {
        let wall = |x: f32| {
            let place = placed(
                vec3(x, 284.0, -500.0),
                vec3(0.0, 0.0, 4500.0),
                vec3(0.0, 200.0, 0.0),
            );
            crossed([place].into_iter(), FULL)
        };
        assert_eq!(wall(212.0), [0, 0, 512, 768]);
        assert_eq!(wall(512.0), [0, 0, 1024, 768]);
        let behind = placed(
            vec3(0.0, 0.0, -900.0),
            vec3(900.0, 0.0, 0.0),
            vec3(0.0, 700.0, 0.0),
        );
        let [x0, y0, x1, y1] = crossed([behind].into_iter(), FULL);
        assert!(x1 - x0 <= STEP && y1 - y0 <= STEP);
    }

    #[test]
    fn no_seen_part_of_a_layer_falls_outside_what_is_kept() {
        let mut seed = 7u32;
        let mut roll = |span: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * span
        };
        let (mut smaller, mut lost) = (0, Vec::new());
        for n in 0..4000 {
            let mut near = |s: f32| vec3(roll(s) + 512.0, roll(s) + 384.0, roll(s));
            let corner = near(4000.0);
            let middle = vec3(512.0, 384.0, 0.0);
            let (along, down) = (near(3000.0) - middle, near(3000.0) - middle);
            let place = placed(corner, along, down);
            let [x0, y0, x1, y1] = crossed([place].into_iter(), FULL).map(|v| v as f32);
            smaller += u32::from((x1 - x0) * (y1 - y0) < 1024.0 * 768.0);
            for k in 0..33 * 33 {
                let (u, v) = ((k % 33) as f32 / 32.0, (k / 33) as f32 / 32.0);
                let p = place * vec4(u, v, 0.0, 1.0);
                let at = vec2(p.x / p.w + 1.0, 1.0 - p.y / p.w) * vec2(512.0, 384.0);
                let seen = p.w > 1e-6 && at.x > 0.0 && at.x < 1024.0 && at.y > 0.0 && at.y < 768.0;
                if seen && !(at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1) {
                    lost.push((n, u, v));
                }
            }
        }
        assert!(lost.is_empty(), "{} points lost: {:?}", lost.len(), lost[0]);
        assert!(smaller > 1000, "only {smaller} were kept smaller");
    }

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
            let (blurred, _) = ctx.compositor().motion_blur_average(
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
