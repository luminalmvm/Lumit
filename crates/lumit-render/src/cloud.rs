use std::sync::Arc;

use lumit_core::fx::drivers::NO_CLONE;
use lumit_core::fx::effects::cloud::{self, Cloud};
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::model::{Composition, Document, Layer, LightKind, ResolvedLight};
use lumit_gpu::fx::cloud::{CloudLayer, CloudLight, Gas, GasView, MAX_CLOUDS};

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
    Some(Cloud::read(stack.get(0)?.params))
}

pub(crate) fn is_cloud_at(l: &Layer, t: f64) -> bool {
    l.switches.visible
        && t >= l.in_point.0.to_f64()
        && t < l.out_point.0.to_f64()
        && cloud::on_layer(l).is_some()
}

pub(crate) fn clouds(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    lights: &[ResolvedLight],
) -> Vec<(uuid::Uuid, CloudLayer)> {
    let sun = lights
        .iter()
        .find(|l| l.kind == LightKind::Parallel)
        .map(|l| {
            let axis = crate::build::shading::lighting_light(l, false).axis;
            (axis.map(|v| -v), l.colour)
        });
    comp.layers
        .iter()
        .filter(|l| is_cloud_at(l, t))
        .filter_map(|l| {
            let inst = cloud::on_layer(l)?;
            let src = Source::find(doc, comp.id, l.id, inst.id, NO_CLONE)?;
            let lt = t - l.start_offset.0.to_f64();
            let rows = rows_at(&src, lt)?;
            let opacity = l.transform.opacity.value_at(lt) as f32 / 100.0;
            if !cloud::shows_gas(&rows, opacity) {
                return None;
            }
            let place = crate::sim::smoke::box_place(&src, t);
            let corner = |c: glam::Vec4| c.truncate().to_array();
            Some((
                l.id,
                CloudLayer {
                    from_box: [
                        corner(place.x_axis),
                        corner(place.y_axis),
                        corner(place.z_axis),
                        corner(place.w_axis),
                    ],
                    coverage: rows.coverage / 100.0,
                    cloud_size: rows.cloud_size,
                    towering: rows.towering / 100.0,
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
                },
            ))
        })
        .take(MAX_CLOUDS)
        .collect()
}

impl Realiser<'_> {
    pub(crate) fn cloud_gas(
        &self,
        clouds: &[CloudLayer],
        camera: Option<lumit_core::model::CameraPose>,
        (width, height): (u32, u32),
        region: Option<lumit_gpu::composite::Region>,
        environment: Option<&lumit_gpu::fx::environment::EnvironmentLight>,
    ) -> Option<Gas> {
        if clouds.is_empty() {
            return None;
        }
        let pose = camera.unwrap_or_else(|| {
            lumit_core::camera::default_pose(f64::from(width), f64::from(height))
        });
        let [right, down, forward] = lumit_core::camera::axes(pose.rotation_deg);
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
        let view = GasView {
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
        };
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
        self.fx
            .cloud_gas(&self.ctx, &view, clouds, environment, &light)
    }
}
