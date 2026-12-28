use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;
use wgpu::util::DeviceExt;

use super::stylise::{PixelSortOp, PIXEL_SORT_MAX_SPAN};
use super::{work_texture, work_texture_as, FxEngine};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    min_v: f32,
    max_v: f32,
    mix_amt: f32,
    matte_on: f32,
    sort_by: u32,
    span_mode: u32,
    stride: u32,
    offset_scale: f32,
    seed: u32,
    vertical: u32,
    reverse: u32,
    phase: u32,
    first_line: i32,
    pad: [u32; 3],
}

const BLOCKS: u32 = 256;
const BLOCKS_TEXELS: u32 = 84;
const KEYS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;

struct Pass {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::ComputePipeline,
}

struct Kernels {
    keys: Pass,
    blocks: Pass,
    place: Pass,
    working: wgpu::TextureFormat,
}

#[cfg(any(
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
pub(super) fn build(ctx: &GpuContext) {
    drop(Kernels::new(ctx));
}

impl Kernels {
    fn new(ctx: &GpuContext) -> Self {
        let module = ctx.effect_shader(
            "fx-pixel-sort",
            concat!(
                include_str!("../fx_noise_core.wgsl"),
                include_str!("../fx_pixelsort.wgsl")
            ),
        );
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let read = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let write = |format| wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        };
        let picture = read(wgpu::TextureSampleType::Float { filterable: false });
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let pass = |label: &str, name: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            let layout = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(label),
                    entries,
                });
            let whole = ctx.effect_layout(label, &[&layout]);
            let pipe = ctx
                .device
                .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&whole),
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                });
            Pass { layout, pipe }
        };
        Self {
            keys: pass(
                "fx-pixel-sort-keys",
                "pixel_sort_keys",
                &[
                    entry(0, picture),
                    entry(3, uniform),
                    entry(4, picture),
                    entry(5, write(KEYS)),
                ],
            ),
            blocks: pass(
                "fx-pixel-sort-blocks",
                "pixel_sort_blocks",
                &[
                    entry(1, read(wgpu::TextureSampleType::Uint)),
                    entry(3, uniform),
                    entry(5, write(KEYS)),
                ],
            ),
            place: pass(
                "fx-pixel-sort",
                "pixel_sort",
                &[
                    entry(0, picture),
                    entry(1, read(wgpu::TextureSampleType::Uint)),
                    entry(2, write(ctx.working())),
                    entry(3, uniform),
                    entry(6, read(wgpu::TextureSampleType::Uint)),
                ],
            ),
            working: ctx.working(),
        }
    }
}

impl FxEngine {
    pub fn pixel_sort(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &PixelSortOp,
    ) -> wgpu::Texture {
        let kernels = self
            .take_kept::<Kernels>()
            .filter(|k| k.working == ctx.working())
            .unwrap_or_else(|| Box::new(Kernels::new(ctx)));
        let (long, lines) = if op.vertical { (h, w) } else { (w, h) };
        let sheet = |texels, label| {
            let [across, down] = if op.vertical {
                [lines, texels]
            } else {
                [texels, lines]
            };
            work_texture_as(ctx, across, down, KEYS, label)
        };
        let runs = long.div_ceil(BLOCKS);
        let keys = sheet(long.div_ceil(4), "fx-pixel-sort-keys");
        let blocks = sheet(runs * BLOCKS_TEXELS, "fx-pixel-sort-blocks");
        let [across, down] = [keys.width(), keys.height()];
        let out = work_texture(ctx, w, h, "fx-pixel-sort-out");
        let stride = op.stride.clamp(1, PIXEL_SORT_MAX_SPAN);
        let [x, y] = op.origin;
        let (along, first_line) = if op.vertical { (y, x) } else { (x, y) };
        let phase = (-along).rem_euclid(stride.cast_signed());
        let params = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-params"),
                contents: bytemuck::bytes_of(&Params {
                    min_v: op.min,
                    max_v: op.max,
                    mix_amt: op.mix,
                    matte_on: f32::from(matte.is_some()),
                    sort_by: op.sort_by,
                    span_mode: op.span_mode,
                    stride,
                    offset_scale: op.offset_scale,
                    seed: op.seed,
                    vertical: u32::from(op.vertical),
                    reverse: u32::from(op.reverse),
                    phase: phase.unsigned_abs(),
                    first_line,
                    pad: [0; 3],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let [src, matte, keys, blocks, dst] = [src, matte.unwrap_or(src), &keys, &blocks, &out]
            .map(|t| t.create_view(&Default::default()));
        let picture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let numbers = wgpu::BindGroupEntry {
            binding: 3,
            resource: params.as_entire_binding(),
        };
        let mut enc = ctx.encoder("fx-pixel-sort");
        let mut run = |pass: &Pass, entries: &[wgpu::BindGroupEntry<'_>], groups: [u32; 2]| {
            let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fx-pixel-sort"),
                layout: &pass.layout,
                entries,
            });
            let mut on = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("fx-pixel-sort"),
                timestamp_writes: None,
            });
            on.set_pipeline(&pass.pipe);
            on.set_bind_group(0, &bind, &[]);
            on.dispatch_workgroups(groups[0], groups[1], 1);
        };
        run(
            &kernels.keys,
            &[
                picture(0, &src),
                numbers.clone(),
                picture(4, &matte),
                picture(5, &keys),
            ],
            [across.div_ceil(8), down.div_ceil(8)],
        );
        run(
            &kernels.blocks,
            &[picture(1, &keys), numbers.clone(), picture(5, &blocks)],
            [runs, lines],
        );
        run(
            &kernels.place,
            &[
                picture(0, &src),
                picture(1, &keys),
                picture(2, &dst),
                numbers,
                picture(6, &blocks),
            ],
            [w.div_ceil(8), h.div_ceil(8)],
        );
        drop(enc);
        self.keep(kernels);
        out
    }
}
