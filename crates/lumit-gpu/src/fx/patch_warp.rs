use crate::GpuContext;

use super::{work_texture, FxEngine};

/// One resolved Bezier warp (docs/08 §3.55). Mirrors
/// `lumit_core::fx::cpu::BezierWarpParams`; the twelve points travel two to a
/// `vec4`, because a `vec2` in a WGSL uniform array has a 16-byte stride and
/// half the uniform would be padding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BezierWarpOp {
    /// The twelve points in AE's clockwise walk from the upper left, raster
    /// pixels.
    pub pts: [[f32; 2]; 12],
    /// Newton steps a pixel, 1..=12.
    pub steps: u32,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
    /// Where the frame sits on the raster, `[x, y, width, height]`. A zero
    /// width is the whole raster.
    pub frame: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BezierWarpParams {
    q: [[f32; 4]; 6],
    mix_amt: f32,
    steps: u32,
    /// 1 = scale the bend from the straight frame by the matte.
    matte_on: f32,
    _pad1: u32,
    frame: [f32; 4],
}

/// One resolved Mesh warp. Mirrors
/// `lumit_core::fx::effects::mesh_warp::MeshWarpParams`.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshWarpOp {
    pub rows: u32,
    pub columns: u32,
    /// The crossings row by row, as fractions of the frame.
    pub pts: Vec<[f32; 2]>,
    /// How far each crossing's row handle reaches, fractions of the frame.
    pub hs: Vec<[f32; 2]>,
    /// How far each crossing's column handle reaches, fractions of the frame.
    pub vs: Vec<[f32; 2]>,
    /// Newton steps a pixel, 1..=12.
    pub steps: u32,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
    /// Where the frame sits on the raster, `[x, y, width, height]`. A zero
    /// width is the whole raster.
    pub frame: [f32; 4],
}

/// The most crossings the kernel's uniform holds.
const MESH_WARP_MAX_VERTICES: usize = 1024;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshWarpParams {
    rows: u32,
    cols: u32,
    steps: u32,
    count: u32,
    mix_amt: f32,
    matte_on: f32,
    _pad0: u32,
    _pad1: u32,
    frame: [f32; 4],
    edges: [[f32; 4]; 16],
    pts: [[f32; 4]; MESH_WARP_MAX_VERTICES * 2],
}

fn grid_edges(op: &MeshWarpOp, frame: [f32; 4]) -> [[f32; 4]; 16] {
    let per_row = op.columns as usize + 1;
    let last_row = op.rows as usize;
    let sides = |at: usize, last: usize| {
        [(at > 0, -1.0f32), (true, 0.0), (at < last, 1.0)]
            .into_iter()
            .filter_map(|(there, side)| there.then_some(side))
    };
    let mut net = Vec::with_capacity(op.pts.len() * 9);
    for (i, ((p, h), v)) in op.pts.iter().zip(&op.hs).zip(&op.vs).enumerate() {
        for across in sides(i % per_row, per_row - 1) {
            for down in sides(i / per_row, last_row) {
                net.push([
                    p[0] + across * h[0] + down * v[0],
                    p[1] + across * h[1] + down * v[1],
                ]);
            }
        }
    }
    std::array::from_fn(|k| {
        let (y, x) = (k as f32 * std::f32::consts::PI / 16.0).sin_cos();
        let (least, most) = net
            .iter()
            .map(|q| q[0] * x + q[1] * y)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(least, most), at| {
                (least.min(at), most.max(at))
            });
        let slack = 1.5 * (x.abs() / frame[2] + y.abs() / frame[3]);
        [x, y, least - slack, most + slack]
    })
}

impl FxEngine {
    pub fn bezier_warp(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &BezierWarpOp,
    ) -> wgpu::Texture {
        let out = work_texture(ctx, w, h, "fx-bezier-warp-out");
        let mut q = [[0.0f32; 4]; 6];
        for (i, pair) in q.iter_mut().enumerate() {
            *pair = [
                op.pts[i * 2][0],
                op.pts[i * 2][1],
                op.pts[i * 2 + 1][0],
                op.pts[i * 2 + 1][1],
            ];
        }
        self.dispatch_matted(
            ctx,
            &self.bezier_warp,
            src,
            src,
            matte,
            &out,
            w,
            h,
            bytemuck::bytes_of(&BezierWarpParams {
                q,
                mix_amt: op.mix,
                steps: op.steps,
                matte_on: f32::from(matte.is_some()),
                _pad1: 0,
                frame: if op.frame[2] > 0.0 {
                    op.frame
                } else {
                    [0.0, 0.0, w as f32, h as f32]
                },
            }),
        );
        out
    }

    /// Apply one Mesh warp to a linear working texture, returning a new
    /// texture of the same size. A grid that does not fit the kernel, or does
    /// not match its own size, is drawn flat.
    pub fn mesh_warp(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        w: u32,
        h: u32,
        matte: Option<&wgpu::Texture>,
        op: &MeshWarpOp,
    ) -> wgpu::Texture {
        let out = super::overwrite_texture(ctx, w, h, "fx-mesh-warp-out");
        let count = ((op.rows + 1) * (op.columns + 1)) as usize;
        let frame = if op.frame[2] > 0.0 {
            op.frame
        } else {
            [0.0, 0.0, w as f32, h as f32]
        };
        let mut params = MeshWarpParams {
            rows: op.rows.max(1),
            cols: op.columns.max(1),
            steps: op.steps,
            count: count as u32,
            mix_amt: op.mix,
            matte_on: f32::from(matte.is_some()),
            _pad0: 0,
            _pad1: 0,
            frame,
            edges: grid_edges(op, frame),
            pts: [[0.0; 4]; MESH_WARP_MAX_VERTICES * 2],
        };
        if count > MESH_WARP_MAX_VERTICES
            || op.pts.len() != count
            || op.hs.len() != count
            || op.vs.len() != count
        {
            params.mix_amt = 0.0;
        } else {
            for i in 0..count {
                let (p, h, v) = (op.pts[i], op.hs[i], op.vs[i]);
                params.pts[i * 2] = [p[0], p[1], h[0], h[1]];
                params.pts[i * 2 + 1] = [v[0], v[1], 0.0, 0.0];
            }
        }
        let field = self.warp_coordinates(ctx, src, [w, h], &params);
        let (pipeline, coords) = match &field {
            Some(map) => (&self.mesh_sample, map),
            None => (&self.mesh_warp, src),
        };
        self.dispatch_matted(
            ctx,
            pipeline,
            src,
            coords,
            matte,
            &out,
            w,
            h,
            bytemuck::bytes_of(&params),
        );
        out
    }

    fn warp_coordinates(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        size: [u32; 2],
        params: &MeshWarpParams,
    ) -> Option<wgpu::Texture> {
        const BUDGET: u64 = 192 * 1024 * 1024;
        const LIMIT: usize = 16;
        let bytes = crate::texture_bytes(wgpu::TextureFormat::Rgba32Float, size[0], size[1]);
        if ctx.vram_pressure().should_trim() {
            *self.mesh_fields.lock().ok()? = Fields::default();
            return None;
        }
        if bytes > BUDGET || params.count as usize > MESH_WARP_MAX_VERTICES {
            return None;
        }
        let key = Geometry {
            size,
            mesh: [params.rows, params.cols, params.steps, params.count],
            frame: params.frame.map(f32::to_bits),
            points: params.pts[..(params.count as usize * 6).div_ceil(4)].into(),
        };
        {
            let mut fields = self.mesh_fields.lock().ok()?;
            if let Some(i) = fields.maps.iter().position(|m| m.key == key) {
                let map = fields.maps.remove(i)?;
                let texture = map.texture.clone();
                fields.maps.push_back(map);
                return Some(texture);
            }
            if !fields.recent.contains(&key) {
                if fields.recent.len() >= LIMIT {
                    fields.recent.pop_front();
                }
                fields.recent.push_back(key);
                return None;
            }
            while fields.maps.len() >= LIMIT
                || fields.maps.iter().map(|m| m.room.bytes()).sum::<u64>() + bytes > BUDGET
            {
                fields.maps.pop_front()?;
            }
        }
        let room = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes)?;
        let texture = self.dispatch_field(
            ctx,
            src,
            size,
            &self.mesh_field,
            bytemuck::bytes_of(params),
            "fx-mesh-field",
        );
        if let Ok(mut fields) = self.mesh_fields.lock() {
            if fields.maps.len() < LIMIT
                && fields.maps.iter().map(|m| m.room.bytes()).sum::<u64>() + bytes <= BUDGET
                && !fields.maps.iter().any(|m| m.key == key)
            {
                fields.maps.push_back(Map {
                    key,
                    texture: texture.clone(),
                    room,
                });
            }
        }
        Some(texture)
    }
}

#[derive(PartialEq)]
struct Geometry {
    size: [u32; 2],
    mesh: [u32; 4],
    frame: [u32; 4],
    points: Box<[[f32; 4]]>,
}

struct Map {
    key: Geometry,
    texture: wgpu::Texture,
    room: lumit_budget::Reservation,
}

#[derive(Default)]
pub(super) struct Fields {
    recent: std::collections::VecDeque<Geometry>,
    maps: std::collections::VecDeque<Map>,
}
