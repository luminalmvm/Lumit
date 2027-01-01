use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::fx::drivers::NO_CLONE;
use lumit_core::fx::effects::cloud::{self, Cloud};
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{Composition, Document, Layer, LightKind, ResolvedLight, ShadowMode};
use lumit_gpu::fx::cloud::map::{CloudMap, MAP_SIDE};
use lumit_gpu::fx::cloud::shade::CloudShades;
use lumit_gpu::fx::cloud::shutter::SHUTTER_MOST;
use lumit_gpu::fx::cloud::{CloudLayer, CloudLight, Gas, GasView, Sun, MAX_CLOUDS};
use lumit_gpu::fx::lighting::LightingShadows;
use lumit_gpu::mesh::shadow::ShadowMaps;

use crate::draw::{CompLayerDraw, DrawSource};
use crate::realise::Realiser;
use crate::sim::Source;

fn rows_at(src: &Source<'_>, lt: f64) -> Option<Cloud> {
    let tc = lt + src.layer.start_offset.0.to_f64();
    let diag = f64::from(src.comp.width).hypot(f64::from(src.comp.height)) as f32;
    let audio = crate::audio_tap::DocumentAudio::new(src.doc, src.comp, tc);
    let drivers = lumit_core::fx::drivers::resolve_drivers(
        &src.layer.graph,
        lt,
        src.context(tc),
        Some(&audio),
    );
    let stack = lumit_core::fx::resolved::resolve_instance(
        src.inst,
        &drivers,
        lt,
        diag,
        1.0,
        &lumit_core::fx::markers::MarkerContext::NONE,
        src.context(tc),
    );
    let params = stack.get(0)?.params;
    let mut rows = Cloud::read(params);
    rows.wind_speed = params.float(Cloud::DERIVED_WIND, rows.wind_speed);
    Some(rows)
}

pub(crate) fn is_cloud_at(comp: &Composition, l: &Layer, t: f64) -> bool {
    t >= l.in_point.0.to_f64()
        && t < l.out_point.0.to_f64()
        && cloud::on_layer(l).is_some()
        && lumit_core::occlusion::shown(comp, l)
}

pub struct MapDraw {
    source: CompLayerDraw,
    key: Option<u128>,
}

pub(crate) fn map_layers(comp: &Composition, spliced: bool) -> Vec<uuid::Uuid> {
    if spliced {
        return Vec::new();
    }
    cloud::map_layers(comp)
}

pub(crate) fn take_maps(
    draws: &mut Vec<CompLayerDraw>,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    pixels_by_layer: &HashMap<uuid::Uuid, &crate::decode::CompLayerPixels>,
) -> Vec<(uuid::Uuid, Arc<MapDraw>)> {
    let named = cloud::map_layers(comp);
    if named.is_empty() {
        return Vec::new();
    }
    let pictured = |d: &CompLayerDraw| {
        matches!(
            d.source,
            DrawSource::Pixels { .. } | DrawSource::Nested { .. } | DrawSource::Graph(_)
        )
    };
    let (maps, rest): (Vec<_>, Vec<_>) = std::mem::take(draws)
        .into_iter()
        .partition(|d| pictured(d) && named.contains(&d.layer));
    *draws = rest;
    maps.into_iter()
        .map(|mut source| {
            let key = crate::environment::lay_flat(&mut source, doc, comp, t, pixels_by_layer);
            let (w, h) = (
                source.natural_size.0.max(1.0),
                source.natural_size.1.max(1.0),
            );
            let side = MAP_SIDE as f32;
            source.position = (side * 0.5, side * 0.5);
            source.scale = (100.0 * side / w, 100.0 * side / h);
            (source.layer, Arc::new(MapDraw { source, key }))
        })
        .collect()
}

pub(crate) fn sharp_in_samples(comp: &mut Composition) {
    for l in &mut comp.layers {
        if cloud::on_layer(l).is_some() {
            l.switches.motion_blur = false;
        }
    }
}

pub(crate) fn sharp_sample(comp: &Composition) -> Option<Composition> {
    let any = comp.layers.iter().any(|l| cloud::on_layer(l).is_some());
    any.then(|| {
        let mut comp = comp.clone();
        sharp_in_samples(&mut comp);
        comp
    })
}

pub(crate) fn shutter(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    clouds: &[(uuid::Uuid, CloudLayer, Option<uuid::Uuid>)],
) -> Vec<(f64, lumit_core::model::CameraPose)> {
    let blur = comp.motion_blur;
    if !blur.enabled
        || blur.samples < 2
        || crate::plan::draft_scale().is_some()
        || !clouds.iter().any(|(_, c, _)| c.blur)
    {
        return Vec::new();
    }
    let dt = comp.frame_seconds();
    let camera = |at: f64| comp.active_camera(at).map(|l| l.id);
    let own = camera(t);
    blur.offsets(blur.samples.min(SHUTTER_MOST as u32))
        .into_iter()
        .map(|off| {
            let at = t + off * dt;
            let seen = if camera(at) == own { at } else { t };
            (at, crate::track::camera_pose(doc, comp, seen))
        })
        .collect()
}

pub(crate) fn clouds(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    lights: &[ResolvedLight],
) -> Vec<(uuid::Uuid, CloudLayer, Option<uuid::Uuid>)> {
    let sun = lights
        .iter()
        .find(|l| l.kind == LightKind::Parallel)
        .map(|l| {
            let axis = crate::build::shading::lighting_light(l, false).axis;
            Sun {
                to_sun: axis.map(|v| -v),
                colour: l.colour,
                shadow: l.shadow_darkness,
            }
        });
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    comp.layers
        .iter()
        .map(|l| (l, clocks.comp_time(l.id, t)))
        .filter(|(l, own)| is_cloud_at(comp, l, *own))
        .flat_map(|(l, own)| cloud_layers((doc, comp, l), (t, own), sun))
        .take(MAX_CLOUDS)
        .collect()
}

fn cloud_layers(
    (doc, comp, l): (&Arc<Document>, &Composition, &Layer),
    (shown, t): (f64, f64),
    sun: Option<Sun>,
) -> Vec<(uuid::Uuid, CloudLayer, Option<uuid::Uuid>)> {
    let read = || {
        let inst = cloud::on_layer(l)?;
        let src = Source::find(doc, comp.id, l.id, inst.id, NO_CLONE)?;
        let lt = t - l.start_offset.0.to_f64();
        Some((inst, rows_at(&src, lt)?, src, lt))
    };
    let Some((inst, rows, src, lt)) = read() else {
        return Vec::new();
    };
    let opacity = l
        .transform
        .opacity
        .value_at_with_context(lt, crate::sim::smoke::context(&src, t)) as f32
        / 100.0;
    if !cloud::shows_gas(&rows, opacity) {
        return Vec::new();
    }
    let place = crate::sim::smoke::box_place(&src, comp, shown);
    let map = cloud::coverage_map(comp, l, inst).map(|m| m.id);
    let material = &l.transform.material;
    let low = CloudLayer {
        from_box: placed(place, &rows),
        coverage: rows.coverage / 100.0,
        cloud_size: rows.cloud_size,
        towering: rows.towering / 100.0,
        rounding: rows.rounding / 100.0,
        billows: rows.billows / 100.0,
        hardness: rows.hardness / 100.0,
        detail: rows.detail / 100.0,
        detail_size: rows.detail_size,
        density: rows.density,
        opacity,
        seed: rows.seed.max(0) as u32,
        wind_speed: rows.wind_speed,
        wind_direction: rows.wind_direction,
        evolution: rows.evolution,
        time: t,
        sun,
        sun_elevation: rows.sun_elevation,
        sun_direction: rows.sun_direction,
        sky_colour: [rows.sky_colour[0], rows.sky_colour[1], rows.sky_colour[2]],
        sky_light: rows.sky_light,
        silver_lining: rows.silver_lining,
        softness: rows.softness,
        quality: rows.quality,
        endless: rows.endless,
        fade_distance: rows.fade_distance,
        variety: rows.variety / 100.0,
        anvil: rows.anvil / 100.0,
        soft_base: rows.soft_base / 100.0,
        wisps: rows.wisps / 100.0,
        streaks: rows.streaks / 100.0,
        streak_direction: rows.streak_direction,
        ripples: rows.ripples / 100.0,
        patchiness: rows.patchiness / 100.0,
        fine_detail: rows.fine_detail / 100.0,
        contrast: rows.contrast / 100.0,
        sun_colour: [rows.sun_colour[0], rows.sun_colour[1], rows.sun_colour[2]],
        blur: l.switches.motion_blur,
        casts: material.casts_shadows != ShadowMode::Off,
        accepts: material.accepts_shadows != ShadowMode::Off,
        hidden: material.casts_shadows == ShadowMode::Only,
    };
    let high = above(&low, &rows).map(|high| (l.id, high, None));
    [Some((l.id, low, map)), high]
        .into_iter()
        .flatten()
        .collect()
}

fn placed(place: glam::Mat4, rows: &Cloud) -> [[f32; 3]; 4] {
    let [x, y, z, w] =
        [place.x_axis, place.y_axis, place.z_axis, place.w_axis].map(glam::Vec4::truncate);
    let down = y.normalize_or_zero();
    if !rows.endless || (rows.height <= 0.0 && rows.altitude <= 0.0) {
        return [x, y, z, w].map(Into::into);
    }
    let tall = if rows.height > 0.0 {
        down * rows.height
    } else {
        y
    };
    let base = w + y - down * rows.altitude;
    [x, tall, z, base - tall].map(Into::into)
}

fn above(low: &CloudLayer, rows: &Cloud) -> Option<CloudLayer> {
    if rows.high_cloud <= 0.0 || !rows.endless {
        return None;
    }
    let [x, y, z, w] = low.from_box.map(glam::Vec3::from);
    let down = y.normalize_or_zero();
    let size = low.cloud_size * 2.5;
    let tall = down * (0.12 * size);
    let base = w + y - down * rows.high_cloud_height;
    Some(CloudLayer {
        from_box: [x, tall, z, base - tall].map(Into::into),
        coverage: rows.high_cloud / 100.0,
        cloud_size: size,
        towering: 0.6,
        rounding: 0.0,
        billows: 0.3,
        hardness: 0.0,
        detail: 1.0,
        detail_size: size * 0.2,
        density: 6.0,
        seed: low.seed.wrapping_add(1),
        wind_speed: low.wind_speed * 0.5,
        quality: low.quality.min(1),
        variety: 0.0,
        anvil: 0.0,
        soft_base: 1.0,
        wisps: 1.0,
        streaks: 0.8,
        ripples: 0.0,
        patchiness: 1.0,
        fine_detail: 0.0,
        contrast: 0.0,
        casts: false,
        ..low.clone()
    })
}

fn takes(l: &CompLayerDraw) -> bool {
    l.three_d
        && l.material.accepts_shadows != LightingShadows::Off
        && l.lights.iter().any(|g| g.shadow_darkness > 0.0)
}

fn airy(haze: &crate::haze::HazeLights) -> bool {
    haze.lights
        .iter()
        .any(|(l, h)| h.amount > 0.0 && l.shadow_darkness > 0.0)
}

fn shades(haze: &crate::haze::HazeLights) -> bool {
    haze.clouds.iter().any(CloudLayer::casts_shadow)
}

pub(crate) fn shades_any(haze: Option<&crate::haze::HazeLights>, layers: &[CompLayerDraw]) -> bool {
    haze.is_some_and(shades) && layers.iter().any(takes)
}

impl Realiser<'_> {
    fn cloud_map(&self, d: &MapDraw) -> CloudMap {
        let key = d.key.map(|k| {
            let mut hash = blake3::Hasher::new();
            hash.update(b"cloud-map/");
            hash.update(&k.to_le_bytes());
            let mut name = [0u8; 16];
            name.copy_from_slice(&hash.finalize().as_bytes()[..16]);
            u128::from_le_bytes(name)
        });
        if let Some(kept) = key.and_then(|k| self.fx.kept_cloud_map(k)) {
            return kept;
        }
        let whole = self.magnified(1.0 / self.render_scale.max(1e-6));
        let picture = whole.realise(
            None,
            MAP_SIDE,
            MAP_SIDE,
            [0.0; 4],
            std::slice::from_ref(&d.source),
        );
        let key = key.filter(|_| !crate::cancel::requested());
        self.fx.cloud_map(&self.ctx, key, &picture)
    }

    pub(crate) fn with_cloud_shades(
        &self,
        models: Option<ShadowMaps>,
        haze: Option<&crate::haze::HazeLights>,
        layers: &[CompLayerDraw],
        grown: &[(f32, f32)],
        view: ([f32; 3], (u32, u32)),
    ) -> Option<ShadowMaps> {
        let clouds = haze.and_then(|h| self.cloud_shades(h, layers, grown, view));
        ShadowMaps::joined(models, clouds)
    }

    fn cloud_shades(
        &self,
        haze: &crate::haze::HazeLights,
        layers: &[CompLayerDraw],
        grown: &[(f32, f32)],
        (eye, (width, height)): ([f32; 3], (u32, u32)),
    ) -> Option<CloudShades> {
        let airy = airy(haze);
        if !shades(haze) || !crate::model::display().takes_shadows() {
            return None;
        }
        let mut receivers: Vec<[f32; 3]> = Vec::new();
        let seen = |l: &&CompLayerDraw| takes(l) || (airy && l.three_d);
        for (l, g) in layers.iter().zip(grown).filter(|(l, _)| seen(l)) {
            match crate::model_layer::corners(l) {
                Some(model) => receivers.extend(model),
                None => receivers.extend(crate::realise::lighting::corners_in_3d(l, *g)),
            }
        }
        if airy {
            let (w, h) = (width as f32, height as f32);
            if receivers.is_empty() {
                receivers.push([w * 0.5, h * 0.5, 0.0]);
            }
            let reach = w.max(h);
            let end = |f: fn(f32, f32) -> f32, from: f32| {
                [0, 1, 2].map(|k| receivers.iter().map(|p| p[k]).fold(from, f))
            };
            let (lo, hi) = (end(f32::min, f32::MAX), end(f32::max, f32::MIN));
            receivers.extend((0..8).map(|k| {
                [0, 1, 2].map(|a| {
                    if k & (1 << a) == 0 {
                        lo[a] - reach
                    } else {
                        hi[a] + reach
                    }
                })
            }));
            receivers.push(eye);
        }
        if receivers.is_empty() {
            return None;
        }
        let maps = self.cloud_maps(haze);
        self.fx.cloud_shades(
            &self.ctx,
            (&haze.clouds, &maps),
            &receivers,
            self.render_scale,
        )
    }

    fn cloud_maps(&self, haze: &crate::haze::HazeLights) -> Vec<Option<CloudMap>> {
        haze.maps
            .iter()
            .map(|m| m.as_deref().map(|d| self.cloud_map(d)))
            .collect()
    }

    pub(crate) fn cloud_gas(
        &self,
        haze: &crate::haze::HazeLights,
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        region: Option<lumit_gpu::composite::Region>,
        environment: Option<&lumit_gpu::fx::environment::EnvironmentLight>,
    ) -> Option<Gas> {
        let clouds = &haze.clouds;
        if clouds.is_empty() {
            return None;
        }
        let maps = self.cloud_maps(haze);
        let pose = camera.unwrap_or_else(|| {
            lumit_core::camera::default_pose(f64::from(width), f64::from(height))
        });
        let v = |p: (f64, f64, f64)| [p.0 as f32, p.1 as f32, p.2 as f32];
        let (tw, th, seen) = match region {
            Some(r) => {
                let (tw, th) = r.target_size(self.render_scale);
                (tw, th, [r.x, r.y, r.w, r.h])
            }
            None => {
                let (tw, th) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
                (tw, th, [0.0, 0.0, width as f32, height as f32])
            }
        };
        let (ftw, fth) = lumit_gpu::composite::scaled_size(width, height, self.render_scale);
        let lens = crate::haze::lens(&pose);
        let view_of = |pose: &lumit_core::model::CameraPose| {
            let [right, down, forward] = lumit_core::camera::axes(pose.rotation_deg);
            GasView {
                eye: v(pose.position),
                right: v(right),
                down: v(down),
                forward: v(forward),
                zoom: pose.zoom.max(1.0) as f32,
                comp: (width as f32, height as f32),
                pixel: [
                    seen[2] / tw.max(1) as f32,
                    seen[3] / th.max(1) as f32,
                    seen[0],
                    seen[1],
                ],
                whole: [
                    width as f32 / ftw.max(1) as f32,
                    height as f32 / fth.max(1) as f32,
                    0.0,
                    0.0,
                ],
                lens,
            }
        };
        let view = view_of(&pose);
        let samples: Vec<(GasView, f64)> = haze
            .shutter
            .iter()
            .map(|(at, pose)| (view_of(pose), *at))
            .collect();
        let stop = || {
            let stopped = crate::cancel::requested();
            if stopped {
                crate::cancel::cut_short();
            }
            stopped
        };
        let report = crate::profile::report_walk;
        let light = if crate::plan::draft_scale().is_some() {
            CloudLight::Draft
        } else {
            CloudLight::Final {
                stop: &stop,
                report: &report,
            }
        };
        self.fx.cloud_gas(
            &self.ctx,
            (&view, &samples),
            (clouds, &maps),
            environment,
            &light,
        )
    }
}
