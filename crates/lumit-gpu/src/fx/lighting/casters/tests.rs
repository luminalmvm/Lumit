use super::*;
use crate::fx::common::{readback_linear_f32, upload_linear_f32};
use crate::fx::lighting::{LightingMaterial, LightingOp, LightingShadows};
use crate::fx::volumetric::{Haze, HazeOp};
use lumit_core::haze::{jitter, march, HazeLook, HazeView};
use lumit_core::lighting as oracle;
use lumit_core::lighting::{ShadingKind, ShadingLight, ShadowCaster};
use lumit_core::model::{LightFalloff, ShadowMode};

const MANY: usize = 40;
const SPREAD: f32 = 60.0;
const SIDE: u32 = 64;

fn light(kind: LightingKind, at: [f32; 3], axis: [f32; 3], soft: f32) -> LightingLight {
    LightingLight {
        corners: [at; 4],
        colour: [1.0, 0.9, 0.8],
        kind,
        falloff: 0,
        radius_px: 0.0,
        falloff_px: 0.0,
        legacy: false,
        cone_cos: -2.0,
        cone_inner: -2.0,
        axis,
        shadow_darkness: 1.0,
        shadow_diffusion: soft,
    }
}

fn shading(l: &LightingLight) -> ShadingLight {
    ShadingLight {
        corners: l.corners,
        colour: l.colour,
        kind: match l.kind {
            LightingKind::Point => ShadingKind::Point,
            LightingKind::Area => ShadingKind::Area,
            LightingKind::Parallel => ShadingKind::Parallel,
            LightingKind::Ambient => ShadingKind::Ambient,
        },
        falloff: LightFalloff::None,
        radius_px: l.radius_px,
        falloff_px: l.falloff_px,
        legacy: l.legacy,
        cone_cos: l.cone_cos,
        cone_inner: l.cone_inner,
        axis: l.axis,
        shadow_darkness: l.shadow_darkness,
        shadow_diffusion: l.shadow_diffusion,
    }
}

struct Cards {
    planes: Vec<CasterPlane>,
    pictures: Vec<Vec<f32>>,
    textures: Vec<wgpu::Texture>,
}

impl Cards {
    fn new(ctx: &GpuContext) -> Self {
        let planes: Vec<CasterPlane> = (0..MANY)
            .map(|i| {
                let (x, y) = ((i % 8) as f32, (i / 8) as f32);
                let lean = (i % 5) as f32 - 2.0;
                CasterPlane {
                    origin: [
                        x * 24.0 + 2.0,
                        y * 31.0 + 3.0,
                        -20.0 - (i * 7 % 40) as f32 * 3.0,
                    ],
                    u: [18.0, 0.0, lean * 2.0],
                    v: [lean, 20.0 - lean.abs() * 6.0, 0.0],
                    transmission: if i % 3 == 0 { 0.7 } else { 0.0 },
                    opacity: 1.0 - (i % 4) as f32 * 0.1,
                }
            })
            .collect();
        let pictures: Vec<Vec<f32>> = (0..MANY)
            .map(|i| {
                let tint = [i % 2, i / 2 % 2, i / 4 % 2].map(|c| 0.2 + c as f32 * 0.6);
                (0..64)
                    .flat_map(|t| {
                        let a = if (t % 8 + t / 8) % 5 == 0 { 0.2 } else { 1.0 };
                        [tint[0] * a, tint[1] * a, tint[2] * a, a]
                    })
                    .collect()
            })
            .collect();
        let textures = pictures
            .iter()
            .map(|p| upload_linear_f32(ctx, p, 8, 8))
            .collect();
        Self {
            planes,
            pictures,
            textures,
        }
    }

    fn on_card(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        encoded: bool,
        lights: &[LightingLight],
    ) -> ShadowCasters {
        let with: Vec<_> = self
            .textures
            .iter()
            .zip(&self.planes)
            .map(|(t, p)| (t, *p))
            .collect();
        fx.shadow_casters(ctx, &with, SIDE, encoded, (SPREAD, Some(lights)))
            .unwrap()
    }

    fn in_core(&self, encoded: bool) -> Vec<ShadowCaster> {
        (0..MANY)
            .map(|i| {
                let (p, size) = (self.planes[i], SIDE);
                let place = oracle::caster_box(size, len(p.u), len(p.v), SPREAD);
                let picture = &self.pictures[i];
                ShadowCaster {
                    origin: p.origin,
                    u: p.u,
                    v: p.v,
                    transmission: p.transmission,
                    place: place.map(|t| t as f32 / size as f32),
                    levels: oracle::caster_square(picture, 8, 8, p.opacity, size, place, encoded),
                    size,
                }
            })
            .collect()
    }
}

fn lights() -> Vec<LightingLight> {
    let (point, sun) = (LightingKind::Point, LightingKind::Parallel);
    vec![
        light(point, [96.0, 80.0, -400.0], [0.0, 0.0, 1.0], 0.0),
        light(point, [30.0, 40.0, -70.0], [0.0, 0.0, 1.0], 0.0),
        light(sun, [96.0, 80.0, -400.0], [-0.3, 0.2, 0.93], 0.0),
        light(point, [150.0, 20.0, -350.0], [0.0, 0.0, 1.0], 12.0),
        light(sun, [96.0, 80.0, -400.0], [0.8, 0.1, 0.5], 25.0),
    ]
}

#[test]
fn forty_casters_shade_a_layer_as_the_oracle_says() {
    let Some(ctx) = crate::test_support::lease() else {
        return crate::no_adapter();
    };
    let (fx, cards, lights) = (ctx.fx(), Cards::new(&ctx), lights());
    let (w, h) = (64u32, 56u32);
    let img = [0.5, 0.4, 0.3, 1.0].repeat((w * h) as usize);
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let floor = ([0.0; 3], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, -1.0]);
    let own = cards.planes[9];
    let step = |v: [f32; 3], n: u32| v.map(|c| c / n as f32);
    let on_card = (own.origin, step(own.u, w), step(own.v, h), [0.0, 0.0, -1.0]);
    let mut each: Vec<Vec<LightingLight>> = lights.iter().map(|l| vec![*l]).collect();
    each.push(lights.clone());
    for encoded in [false, true] {
        let gpu_cards = cards.on_card(fx, &ctx, encoded, &lights);
        let cpu_cards = cards.in_core(encoded);
        for (plane, own_caster) in [(floor, None), (on_card, Some(9))] {
            for only in [false, true] {
                for (k, lit) in each.iter().enumerate() {
                    let (origin, du, dv, normal) = plane;
                    let op = LightingOp {
                        origin,
                        du,
                        dv,
                        normal,
                        material: LightingMaterial {
                            base: 0.0,
                            encoded,
                            accepts_shadows: if only {
                                LightingShadows::Only
                            } else {
                                LightingShadows::On
                            },
                            ..LightingMaterial::default()
                        },
                        lights: lit.clone(),
                        own_caster,
                    };
                    let out = fx.lighting(&ctx, &tex, w, h, &op, Some(&gpu_cards), None, None);
                    let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
                    let surface = oracle::ShadingSurface {
                        origin,
                        du,
                        dv,
                        normal,
                    };
                    let material = oracle::ShadingMaterial {
                        base: 0.0,
                        encoded,
                        accepts_shadows: if only {
                            ShadowMode::Only
                        } else {
                            ShadowMode::On
                        },
                        ..oracle::ShadingMaterial::PLAIN
                    };
                    let cpu_lit: Vec<ShadingLight> = lit.iter().map(shading).collect();
                    let shade = |casters: &[ShadowCaster]| {
                        let mut px = img.clone();
                        oracle::shade_with_shadows(
                            &mut px, w, h, &surface, &material, &cpu_lit, casters, own_caster,
                        );
                        px
                    };
                    let cpu = shade(&cpu_cards);
                    let worst = cpu
                        .iter()
                        .zip(&gpu)
                        .map(|(a, b)| (a - b).abs() / a.abs().max(1.0))
                        .fold(0.0f32, f32::max);
                    let name = format!("light {k}, {encoded} {only} {own_caster:?}");
                    assert!(worst < 2e-2, "{name}: worst difference {worst}");
                    if own_caster.is_none() {
                        assert_ne!(cpu, shade(&cpu_cards[..FEW_CASTERS]), "{name}");
                    }
                }
            }
        }
    }
}

#[test]
fn forty_casters_cut_the_haze_as_the_oracle_says() {
    let Some(ctx) = crate::test_support::lease() else {
        return crate::no_adapter();
    };
    let (fx, cards) = (ctx.fx(), Cards::new(&ctx));
    let (w, h) = (96u32, 80u32);
    let eye = [96.0, 80.0, -500.0];
    let (right, up, forward) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let view = HazeView {
        eye,
        right,
        up,
        forward,
        zoom: 200.0,
        comp: (w as f32, h as f32),
        centre: [96.0, 80.0, -40.0],
        radius: 250.0,
    };
    let look = HazeLook {
        amount: 100.0,
        density: 100.0,
        colour: [1.0; 3],
        falloff: 0.0,
        scatter: 0.0,
        noise: 0.0,
        noise_size: 20.0,
        drift: 0.0,
    };
    let haze = Haze {
        amount: look.amount,
        density: look.density,
        noise_size: look.noise_size,
        ..Haze::default()
    };
    let far = 60000.0;
    let depth = upload_linear_f32(&ctx, &[far, 0.0, 0.0, 1.0].repeat((w * h) as usize), w, h);
    let cpu_cards = cards.in_core(false);
    for (k, mut l) in lights().into_iter().enumerate() {
        l.radius_px = 500.0;
        let op = HazeOp {
            eye,
            right,
            up,
            forward,
            zoom: view.zoom,
            comp: view.comp,
            scale: 1.0,
            near: 0.0,
            centre: view.centre,
            radius: view.radius,
            lights: vec![(l, haze)],
            volumes: Vec::new(),
            lens: None,
            no_shadow: None,
            sparks: false,
        };
        let gpu_cards = cards.on_card(fx, &ctx, false, &[l]);
        let out = fx.haze_scatter(&ctx, &depth, &op, Some(&gpu_cards), None);
        let (hw, hh) = (w / 2, h / 2);
        let gpu = readback_linear_f32(&ctx, &out, hw, hh).unwrap();
        let (mut worst, mut past_sixteen) = (0.0f32, 0.0f32);
        for (x, y) in (0..hh).flat_map(|y| (0..hw).map(move |x| (x, y))) {
            let q = [(x * 2) as f32 + 0.5, (y * 2) as f32 + 0.5];
            let walk =
                |casters| march(&view, q, far, jitter(x, y), &[(shading(&l), look)], casters);
            let (cpu, few) = (walk(&cpu_cards), walk(&cpu_cards[..FEW_CASTERS]));
            let i = ((y * hw + x) * 4) as usize;
            for c in 0..4 {
                worst = worst.max((cpu[c] - gpu[i + c]).abs() / cpu[c].abs().max(0.05));
                past_sixteen = past_sixteen.max((cpu[c] - few[c]).abs());
            }
        }
        assert!(worst < 0.03, "light {k}: worst relative difference {worst}");
        assert!(past_sixteen > 0.001, "light {k}: {past_sixteen}");
    }
}

#[test]
fn lights_past_the_bins_still_reach_every_caster() {
    let stacked = CasterPlane {
        origin: [0.0; 3],
        u: [100.0, 0.0, 0.0],
        v: [0.0, 100.0, 0.0],
        transmission: 0.0,
        opacity: 1.0,
    };
    let casters = vec![(stacked, [0.0, 0.0, 1.0, 1.0]); 3000];
    let sun = |x| light(LightingKind::Parallel, [0.0; 3], [x, 0.0, 1.0], 0.0);
    let mut lights = vec![sun(0.0), sun(0.1)];
    let bins = binned(&casters, 64, &mut lights);
    assert_eq!(lights, [sun(0.0)]);
    assert!(bins.len() <= MOST_BINNED);
    assert!((0..3000).all(|i| bins[i] == i as u32));
}

#[test]
fn a_sheet_holds_every_square_and_stays_near_their_size() {
    for side in [64, 512, 1024, 2048] {
        for cells in [1, 2, 5, 17, 68, 300, 4000] {
            let (page, pages) = sheet(cells, side);
            let held = (page / side).pow(2) * pages;
            assert!(page <= WIDEST_PAGE && page >= side);
            assert!(held as usize >= cells);
            assert!(held as usize - cells < (page / side).pow(2) as usize);
        }
    }
    assert_eq!(many_bytes(272, 0, 1024), 68 * 1024 * 1024 * 16 / 3);
}

#[test]
fn the_document_and_the_shaders_agree_on_how_many_casters_are_few() {
    assert_eq!(FEW_CASTERS, lumit_core::shadow_size::FEW_CASTERS);
}
