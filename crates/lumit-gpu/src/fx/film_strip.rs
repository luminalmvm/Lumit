use super::{work_texture, FxEngine};
use crate::GpuContext;

pub const MOST_FRAMES: usize = 32;
pub const BEND_ENTRIES: usize = 256;

pub(super) const FLAT: &str = concat!(
    "const LAID: bool = false;\n",
    include_str!("../fx_film_strip.wgsl")
);
pub(super) const LAID: &str = concat!(
    "const LAID: bool = true;\n",
    include_str!("../fx_film_strip.wgsl")
);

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

pub const SHEET_ROWS: usize = 8;
const ROWS_FROM: usize = 4;
const CELLS_FROM: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SheetRow {
    pub at: [f32; 3],
    pub across: [f32; 3],
    pub ahead: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetPart {
    pub rect: [u32; 4],
    pub inner: [f32; 4],
    pub along: [f32; 2],
    pub px: f32,
    pub rows: [SheetRow; SHEET_ROWS],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetLay {
    pub ends: [f32; 2],
    pub cut: bool,
    pub flight: [f32; 2],
    pub width: f32,
    pub cup: f32,
    pub front: f32,
    pub across: f32,
    pub baked: bool,
}

pub struct SheetCells {
    pub rects: Vec<[u32; 4]>,
    pub size: [u32; 2],
    pub crop: [f32; 2],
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
        let letters = upload(ctx, lettering);
        let rects = (0..many).map(|i| {
            [
                i % columns * cell[0],
                i / columns * cell[1],
                cell[0],
                cell[1],
            ]
        });
        let atlas = self.packed(ctx, size, crop, rects.zip(pictures), &letters);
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

    fn packed(
        &self,
        ctx: &GpuContext,
        size: [u32; 2],
        crop: [f32; 2],
        pictures: impl Iterator<Item = ([u32; 4], Option<wgpu::Texture>)>,
        blank: &wgpu::Texture,
    ) -> wgpu::Texture {
        let atlas = work_texture(ctx, size[0], size[1], "fx-film-strip-pictures");
        for ([x, y, w, h], picture) in pictures {
            let pack = PackParams {
                origin: [x, y].map(|v| v as i32),
                size: [w, h].map(|v| v as i32),
                crop,
                blank: i32::from(picture.is_none()),
                _pad: 0,
            };
            let picture = picture.as_ref().unwrap_or(blank);
            let groups = [w, h].map(|side| side.div_ceil(8));
            let bytes = bytemuck::bytes_of(&pack);
            let pass = &self.film_strip_pack;
            self.dispatch_groups(ctx, pass, picture, picture, None, &atlas, groups, bytes);
            ctx.flush_if_heavy();
        }
        atlas
    }

    pub fn film_cell(
        &self,
        ctx: &GpuContext,
        picture: &wgpu::Texture,
        size: [u32; 2],
        crop: [f32; 2],
    ) -> wgpu::Texture {
        let whole = [0, 0, size[0], size[1]];
        let one = std::iter::once((whole, Some(picture.clone())));
        self.packed(ctx, size, crop, one, picture)
    }

    fn gathered(
        &self,
        ctx: &GpuContext,
        cells: &SheetCells,
        made: impl Iterator<Item = Option<wgpu::Texture>>,
        blank: &wgpu::Texture,
    ) -> wgpu::Texture {
        let made: Vec<_> = cells.rects.iter().copied().zip(made).collect();
        let none = made.iter().filter(|(_, cell)| cell.is_none());
        let none = none.map(|(rect, _)| (*rect, None));
        let atlas = self.packed(ctx, cells.size, cells.crop, none, blank);
        for ([x, y, width, height], cell) in made {
            let Some(cell) = cell else { continue };
            ctx.encoder("fx-film-cells").copy_texture_to_texture(
                cell.as_image_copy(),
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    ..atlas.as_image_copy()
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        atlas
    }

    pub fn film_sheet(
        &self,
        ctx: &GpuContext,
        mut params: StripParams,
        (lay, parts, size): (&SheetLay, &[SheetPart], [u32; 2]),
        cells: &SheetCells,
        made: impl Iterator<Item = Option<wgpu::Texture>>,
        lettering: &Lettering,
    ) -> wgpu::Texture {
        let letters = upload(ctx, lettering);
        let atlas = self.gathered(ctx, cells, made, &letters);
        let atlas_size = [atlas.width() as f32, atlas.height() as f32];
        let room = params.bend.iter_mut().skip(CELLS_FROM);
        for (to, rect) in room.zip(&cells.rects) {
            *to = rect.map(|v| v as f32);
        }
        let out = work_texture(ctx, size[0], size[1], "fx-film-sheet");
        for part in parts {
            let [x, y, w, h] = part.rect;
            params.size = [w as f32, h as f32];
            params.view = part.px;
            let [left, top, long, tall] = part.inner;
            params.cell = [long, tall, atlas_size[0], atlas_size[1]];
            let head = [
                [x as f32, y as f32, left, top],
                [part.along[0], part.along[1], lay.ends[0], lay.ends[1]],
                [lay.width, lay.cup, lay.front, f32::from(u8::from(lay.cut))],
                [
                    lay.flight[0],
                    lay.flight[1],
                    f32::from(u8::from(lay.baked)),
                    lay.across,
                ],
            ];
            let wide = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
            let rows = part.rows.iter().flat_map(|r| [r.at, r.across, r.ahead]);
            let rows = rows.map(wide);
            for (to, from) in params.bend.iter_mut().zip(head.into_iter().chain(rows)) {
                *to = from;
            }
            let groups = [w, h].map(|side| side.div_ceil(8));
            let bytes = bytemuck::bytes_of(&params);
            let pass = &self.film_sheet;
            self.dispatch_groups(ctx, pass, &atlas, &letters, None, &out, groups, bytes);
        }
        ctx.recycle(atlas);
        out
    }
}

const _: () = assert!(ROWS_FROM + 3 * SHEET_ROWS <= CELLS_FROM);
const _: () = assert!(CELLS_FROM + MOST_FRAMES <= BEND_ENTRIES);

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
