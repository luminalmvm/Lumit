use super::{work_texture, FxEngine};
use crate::GpuContext;

pub const MOST_FRAMES: usize = 32;
pub const BEND_ENTRIES: usize = 256;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StripParams {
    pub size: [f32; 2],
    pub view: f32,
    pub run: f32,
    pub open: f32,
    pub close: f32,
    pub base: i32,
    pub low: i32,
    pub film: [f32; 4],
    pub hole: [f32; 4],
    pub gate: [f32; 4],
    pub band: [f32; 4],
    pub track: [f32; 4],
    pub look: [f32; 4],
    pub kind: [i32; 4],
    pub count: [i32; 4],
    pub cell: [f32; 4],
    pub slots: [i32; MOST_FRAMES],
    pub bend: [[f32; 4]; BEND_ENTRIES],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PackParams {
    origin: [i32; 2],
    size: [i32; 2],
    crop: [f32; 2],
    blank: i32,
    _pad: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lettering {
    pub width: u32,
    pub height: u32,
    pub cover: Vec<u8>,
}

#[must_use]
pub fn sheet(count: u32, cell: [f32; 2], most: u32) -> (u32, [u32; 2]) {
    let count = count.max(1);
    let most = most as f32;
    let longest = |columns: u32| {
        let rows = count.div_ceil(columns);
        (columns as f32 * cell[0]).max(rows as f32 * cell[1])
    };
    let columns = (1..=count)
        .min_by(|a, b| longest(*a).total_cmp(&longest(*b)))
        .unwrap_or(1);
    let shrink = (most / longest(columns).max(1.0)).min(1.0);
    let side = |v: f32| ((v * shrink).floor() as u32).max(1);
    (columns, cell.map(side))
}

impl FxEngine {
    pub fn film_strip(
        &self,
        ctx: &GpuContext,
        mut params: StripParams,
        (cell, crop): ([f32; 2], [f32; 2]),
        pictures: impl ExactSizeIterator<Item = Option<wgpu::Texture>>,
        lettering: &Lettering,
    ) -> wgpu::Texture {
        let [w, h] = params.size.map(|side| side as u32);
        let many = (pictures.len() as u32).max(1);
        let most = ctx.device.limits().max_texture_dimension_2d;
        let (columns, cell) = sheet(many, cell, most);
        let size = [columns * cell[0], many.div_ceil(columns) * cell[1]];
        let atlas = work_texture(ctx, size[0], size[1], "fx-film-strip-pictures");
        let letters = upload(ctx, lettering);
        for (i, picture) in pictures.enumerate() {
            let i = i as u32;
            let pack = PackParams {
                origin: [i % columns * cell[0], i / columns * cell[1]].map(|v| v as i32),
                size: cell.map(|v| v as i32),
                crop,
                blank: i32::from(picture.is_none()),
                _pad: 0,
            };
            let picture = picture.as_ref().unwrap_or(&letters);
            let groups = cell.map(|side| side.div_ceil(8));
            let bytes = bytemuck::bytes_of(&pack);
            let pass = &self.film_strip_pack;
            self.dispatch_groups(ctx, pass, picture, picture, None, &atlas, groups, bytes);
        }
        params.count[2] = columns as i32;
        params.cell = [cell[0], cell[1], size[0], size[1]].map(|v| v as f32);
        let out = work_texture(ctx, w, h, "fx-film-strip-out");
        let groups = [w, h].map(|side| side.div_ceil(8));
        let bytes = bytemuck::bytes_of(&params);
        let pass = &self.film_strip;
        self.dispatch_groups(ctx, pass, &atlas, &letters, None, &out, groups, bytes);
        ctx.recycle(atlas);
        out
    }
}

fn upload(ctx: &GpuContext, lettering: &Lettering) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    let blank = Lettering {
        width: 1,
        height: 1,
        cover: vec![0],
    };
    let whole = (lettering.width * lettering.height) as usize == lettering.cover.len();
    let drawn = match whole && !lettering.cover.is_empty() {
        true => lettering,
        false => &blank,
    };
    ctx.device.create_texture_with_data(
        &ctx.queue,
        &wgpu::TextureDescriptor {
            label: Some("fx-film-strip-lettering"),
            size: wgpu::Extent3d {
                width: drawn.width,
                height: drawn.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &drawn.cover,
    )
}
