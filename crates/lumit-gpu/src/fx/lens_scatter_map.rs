use lumit_budget::Tier;

use crate::GpuContext;

use super::fft::{FftFx, GRID};
use super::lens_scatter::{LensScatterFx, Params, Uniforms};
use super::work_texture_as;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapImage {
    pub key: u64,
    pub size: [u32; 2],
    pub texels: &'static [f32],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapOp {
    pub amount: f32,
    pub q: u32,
    pub iw: u32,
    pub ih: u32,
    pub n: u32,
    pub m: u32,
    pub kx: u32,
    pub ky: u32,
    pub src: [u32; 2],
    pub centre: [f32; 2],
    pub mat: [f32; 4],
    pub core: f32,
    pub taps: u32,
    pub image: Option<MapImage>,
}

const CACHE_CAP: usize = 2;

impl super::FxEngine {
    pub fn let_go_of_lens_scatter(&self) {
        if let Some(fx) = self.lens_scatter.get() {
            let spectra = fx.spectra.lock().map(|mut c| std::mem::take(&mut *c));
            let natives = fx.natives.lock().map(|mut c| std::mem::take(&mut *c));
            drop((spectra, natives));
        }
    }
}

impl MapOp {
    fn key(&self) -> Option<u64> {
        let image = self.image?;
        let words = [
            image.key,
            u64::from(self.q),
            u64::from(self.n) << 32 | u64::from(self.m),
            u64::from(self.kx) << 32 | u64::from(self.ky),
            u64::from(self.src[0]) << 32 | u64::from(self.src[1]),
            u64::from(self.centre[0].to_bits()) << 32 | u64::from(self.centre[1].to_bits()),
            u64::from(self.mat[0].to_bits()) << 32 | u64::from(self.mat[1].to_bits()),
            u64::from(self.mat[2].to_bits()) << 32 | u64::from(self.mat[3].to_bits()),
            u64::from(self.core.to_bits()) << 32 | u64::from(self.taps),
        ];
        Some(words.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, w| {
            (h ^ w).wrapping_mul(0x0000_0100_0000_01B3)
        }))
    }
}

fn native(ctx: &GpuContext, fx: &LensScatterFx, image: &MapImage) -> Option<wgpu::Texture> {
    if let Ok(cache) = fx.natives.lock() {
        if let Some((_, t)) = cache.iter().find(|(k, _)| *k == image.key) {
            return Some(t.clone());
        }
    }
    let [w, h] = image.size;
    if w == 0 || h == 0 || image.texels.len() != (w * h * 4) as usize {
        return None;
    }
    use wgpu::util::DeviceExt;
    let tex = ctx.device.create_texture_with_data(
        &ctx.queue,
        &wgpu::TextureDescriptor {
            label: Some("fx-lens-scatter-map"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: GRID,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(image.texels),
    );
    if let Ok(mut cache) = fx.natives.lock() {
        cache.push((image.key, tex.clone()));
    }
    Some(tex)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lens_map(
    ctx: &GpuContext,
    fx: &LensScatterFx,
    src: &wgpu::Texture,
    matte: &wgpu::Texture,
    layer: Option<&wgpu::Texture>,
    base: Params,
    op: &MapOp,
) -> Option<wgpu::Texture> {
    let source = match &op.image {
        Some(image) => native(ctx, fx, image)?,
        None => layer?.clone(),
    };
    let (n, m) = (op.n, op.m);
    let tw = FftFx::twiddles(ctx, n.max(m));
    let mut seed = base;
    seed.dims = [n as i32, m as i32, op.iw as i32, op.ih as i32];
    seed.taps = [op.q as i32, 0, 0, 0];
    let mut place: Params = bytemuck::Zeroable::zeroed();
    place.dims = [n as i32, m as i32, op.kx as i32, op.ky as i32];
    place.taps = [op.src[0] as i32, op.src[1] as i32, op.taps as i32, 0];
    place.wg1 = op.mat;
    place.wg2 = [op.centre[0], op.centre[1], op.core, op.q as f32];
    let u = Uniforms::new(ctx, &[seed, place]);
    let grid = || work_texture_as(ctx, n, m, GRID, "fx-lens-scatter-grid");
    let (a, b) = (grid(), grid());
    u.run(ctx, &fx.map_seed, &[(0, src), (4, matte), (9, &a)], 0, n, m);
    let (spec, spare) = fx.fft.transform(ctx, a, b, n, m, op.ih, false, &tw);
    let key = op.key();
    let cached = key.and_then(|k| {
        let cache = fx.spectra.lock().ok()?;
        cache
            .iter()
            .find(|(c, ..)| *c == k)
            .map(|(_, t, _)| t.clone())
    });
    let mut kept = cached.is_some();
    let kernel = match cached {
        Some(k) => k,
        None => {
            let (k0, k1) = (grid(), grid());
            u.run(ctx, &fx.map_place, &[(0, &source), (9, &k0)], 1, n, m);
            let (ks, other) = fx.fft.transform(ctx, k0, k1, n, m, m, false, &tw);
            ctx.recycle(other);
            let bytes = crate::texture_bytes(GRID, n, m);
            let held = key
                .filter(|_| !ctx.vram_pressure().should_trim())
                .and_then(|k| Some((k, ctx.ledger().try_reserve(Tier::Vram, bytes)?)));
            if let (Some((k, held)), Ok(mut cache)) = (held, fx.spectra.lock()) {
                if cache.len() >= CACHE_CAP {
                    cache.remove(0);
                }
                cache.push((k, ks.clone(), held));
                ctx.hand_off_vram(bytes);
                kept = true;
            }
            ks
        }
    };
    fx.fft.multiply(ctx, &spec, &kernel, &spare, n, m);
    if !kept {
        ctx.recycle(kernel);
    }
    let (out, other) = fx.fft.transform(ctx, spare, spec, n, m, op.ih, true, &tw);
    ctx.recycle(other);
    Some(out)
}
