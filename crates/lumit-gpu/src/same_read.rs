use std::cell::Cell;

const AMD: u32 = 0x1002;
const NVIDIA: u32 = 0x10de;

thread_local! {
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

#[must_use]
pub fn wanted() -> bool {
    #[cfg(any(test, feature = "test-fixtures"))]
    if crate::test_support::cards_own_read() {
        return false;
    }
    crate::adapter_ids().is_some_and(|(vendor, _)| vendor != NVIDIA)
}

#[must_use]
pub fn asked() -> bool {
    ASKED.get() && wanted()
}

#[must_use]
pub fn ask(on: bool) -> Asked {
    Asked(ASKED.replace(on || ASKED.get()))
}

#[must_use]
pub fn start_afresh() -> Asked {
    Asked(ASKED.replace(false))
}

pub struct Asked(bool);

impl Drop for Asked {
    fn drop(&mut self) {
        ASKED.set(self.0);
    }
}

#[must_use]
pub(crate) fn stored(format: wgpu::TextureFormat) -> f32 {
    match format {
        wgpu::TextureFormat::Rgba16Float => 1.0,
        wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb => 2.0,
        wgpu::TextureFormat::Rgba32Float | wgpu::TextureFormat::Rgba8Unorm => 3.0,
        _ => 0.0,
    }
}

#[must_use]
pub(crate) fn kind(format: wgpu::TextureFormat) -> f32 {
    if asked() {
        stored(format)
    } else {
        0.0
    }
}

#[must_use]
pub(crate) fn tabled(picture: &wgpu::Texture) -> bool {
    kind(picture.format()) == 2.0
}

pub(crate) fn with(shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModuleDescriptor<'_> {
    let source = match shader.source {
        wgpu::ShaderSource::Wgsl(text) if text.contains("_as_nvidia(") => {
            let read = include_str!("same_read.wgsl");
            wgpu::ShaderSource::Wgsl(
                format!(
                    "const SAME_READ: bool = {};\nconst AMD_LEVELS: bool = {};\n{read}{text}",
                    asked(),
                    crate::adapter_ids().is_some_and(|(vendor, _)| vendor == AMD),
                )
                .into(),
            )
        }
        other => other,
    };
    wgpu::ShaderModuleDescriptor { source, ..shader }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::fx::common::{readback_linear_f32, upload_linear_f32};

    fn bytes(w: u32, h: u32) -> Vec<u8> {
        let level = |i: u32| (i.wrapping_mul(2_654_435_761) >> 23) as u8;
        (0..w * h * 4)
            .map(|i| if i % 4 == 3 { 255 } else { level(i) })
            .collect()
    }

    #[test]
    fn the_shared_read_is_nvidias_own() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let (w, h) = (61, 47);
        let texels = bytes(w, h);
        let floats: Vec<f32> = texels
            .iter()
            .enumerate()
            .map(|(i, b)| match i % 4 {
                3 => 0.25 + f32::from(*b) / 512.0,
                _ => (f32::from(*b) - 90.0) / 128.0 / (1 << (i % 7)) as f32,
            })
            .collect();
        let plain = |format, bytes: &[u8]| {
            use wgpu::util::DeviceExt as _;
            let size = wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
            let made = wgpu::TextureDescriptor {
                label: Some("same-read-test"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            let order = wgpu::util::TextureDataOrder::LayerMajor;
            ctx.device
                .create_texture_with_data(&ctx.queue, &made, order, bytes)
        };
        let mut pictures = vec![
            ("half floats", upload_linear_f32(&ctx, &floats, w, h)),
            ("bytes", ctx.colour().upload_srgb8(&ctx, &texels, w, h)),
            (
                "plain bytes",
                plain(wgpu::TextureFormat::Rgba8Unorm, &texels),
            ),
        ];
        if ctx
            .device
            .features()
            .contains(wgpu::Features::FLOAT32_FILTERABLE)
        {
            let floats = bytemuck::cast_slice(&floats);
            pictures.push((
                "full floats",
                plain(wgpu::TextureFormat::Rgba32Float, floats),
            ));
        }
        let smooth = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let _asked = super::ask(true);
        let text = r"@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var linear_: sampler;
@group(0) @binding(2) var own: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var shared_: texture_storage_2d<rgba16float, write>;
@compute @workgroup_size(8, 8)
fn both(@builtin(global_invocation_id) at: vec3<u32>) {
    let n = at.x + at.y * 256u;
    let uv = vec2<f32>(vec2<u32>(n * 7919u, n * 104729u) % vec2<u32>(8191u, 8179u)) / 8185.0;
    let by_card = textureSampleLevel(picture, linear_, uv, 0.0);
    textureStore(own, at.xy, by_card);
    textureStore(shared_, at.xy, texel_as_nvidia(picture, linear_, uv, KIND, by_card));
}";
        let nvidia = crate::adapter_ids().is_some_and(|(vendor, _)| vendor == super::NVIDIA);
        for (name, from) in &pictures {
            use crate::own_shader::OwnShaders as _;
            let kind = super::stored(from.format());
            let module = ctx.device.own_shader(wgpu::ShaderModuleDescriptor {
                label: Some("same-read-test"),
                source: wgpu::ShaderSource::Wgsl(
                    text.replace("KIND", &format!("{kind:.1}")).into(),
                ),
            });
            let pipeline = ctx
                .device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("same-read-test"),
                    layout: None,
                    module: &module,
                    entry_point: Some("both"),
                    compilation_options: Default::default(),
                    cache: None,
                });
            let out =
                ["card", "same"].map(|label| crate::fx::overwrite_texture(&ctx, 256, 64, label));
            let view = |t: &wgpu::Texture| t.create_view(&Default::default());
            let (from, card, same) = (view(from), view(&out[0]), view(&out[1]));
            let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    entry(0, wgpu::BindingResource::TextureView(&from)),
                    entry(1, wgpu::BindingResource::Sampler(&smooth)),
                    entry(2, wgpu::BindingResource::TextureView(&card)),
                    entry(3, wgpu::BindingResource::TextureView(&same)),
                ],
            });
            let mut encoder = ctx.encoder("same-read-test");
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(32, 8, 1);
            }
            drop(encoder);
            let [card, same] = out.map(|t| readback_linear_f32(&ctx, &t, 256, 64).unwrap());
            assert!(card.iter().any(|v| *v > 0.5), "{name}: it reads");
            let gaps = |seen: fn(f32) -> f32| {
                let each = card.iter().zip(&same);
                each.map(move |(a, b)| (seen(*a) - seen(*b)).abs())
            };
            let worst = gaps(|v| v).fold(0.0, f32::max);
            let steps = |v: f32| v.max(0.0).powf(1.0 / 2.2) * 255.0;
            eprintln!(
                "{name}: {worst} apart, {} steps of 255, {} of {} over half a step",
                gaps(steps).fold(0.0, f32::max),
                gaps(steps).filter(|v| *v > 0.5).count(),
                card.len(),
            );
            let room = match (nvidia, kind) {
                (true, 3.0) => 0.0005,
                (true, _) => 0.0,
                _ => 0.015,
            };
            assert!(worst <= room, "{name}: {worst} apart");
        }
    }

    #[test]
    fn a_byte_is_the_same_light_on_every_card() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let _asked = super::ask(true);
        let engine = ctx.colour();
        let ramp: Vec<u8> = (0..=255u8).flat_map(|b| [b, b, b, 255]).collect();
        let src = engine.upload_srgb8(&ctx, &ramp, 256, 1);
        let linear = engine.linearise(&ctx, &src);
        let light = readback_linear_f32(&ctx, &linear, 256, 1).unwrap();
        let levels = light.chunks(4).map(|v| (v[0] * 65536.0) as u32);
        eprintln!("levels {:?}", levels.collect::<Vec<_>>());
        for (byte, want) in [
            (0, 0.0),
            (7, 140.0),
            (12, 240.0),
            (15, 312.0),
            (20, 460.0),
            (65, 3456.0),
            (128, 14144.0),
            (184, 31488.0),
            (251, 62976.0),
            (253, 64512.0),
            (255, 65536.0),
        ] {
            assert_eq!(light[byte * 4] * 65536.0, want, "byte {byte}");
        }
    }
}
