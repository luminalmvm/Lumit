use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn op_keys(
    input_key: u128,
    w: u32,
    h_px: u32,
    flare_substitutions: u64,
    ops: &lumit_core::fx::params::ResolvedStack,

    has_neighbours: bool,
    tables: &[Option<ColourTable>],
    layer_inputs: &[LayerInput],
    flare_lens: &[Option<(u64, String)>],
    mattes: &[LayerInput],
    mask_paths: &[lumit_core::mask::MaskPolyline],
    points_schedules: &[lumit_core::fx::points::schedule::PointsSchedule],
    side: &Side<'_>,
) -> Vec<Option<u128>> {
    let mut h = blake3::Hasher::new();
    h.update(b"fxcache/1/");
    h.update(&input_key.to_le_bytes());
    if ops.corner() != [0, 0] {
        h.update(b"corner/");
        for n in ops.corner() {
            h.update(&n.to_le_bytes());
        }
    }
    h.update(&w.to_le_bytes());
    h.update(&h_px.to_le_bytes());
    h.update(&flare_substitutions.to_le_bytes());
    let (mut lut_i, mut dof_i, mut flare_i, mut matte_i, mut path_i) = (0, 0, 0, 0, 0);
    let mut sched_i = 0usize;
    let (mut roto_i, mut plane_i) = (0usize, 0usize);
    let mut broken = false;
    ops.iter()
        .map(|resolved| {
            let schema = resolved.def.schema();
            broken |= crate::realise::scene::is_scene_op(&resolved);
            op_clock::feed(&resolved, &mut h);
            for _ in 0..schema.mask_path_count() {
                if let Some(p) = mask_paths.get(path_i) {
                    h.update(&[u8::from(p.closed)]);
                    h.update(&p.feather.to_le_bytes());
                    h.update(&p.expansion.to_le_bytes());
                    for pt in &p.points {
                        h.update(&pt[0].to_le_bytes());
                        h.update(&pt[1].to_le_bytes());
                    }
                }
                path_i += 1;
            }

            if lumit_core::fx::points::wants_carriage_of(resolved.def) {
                if let Some(sched) = points_schedules.get(sched_i) {
                    h.update(&sched.t.to_le_bytes());
                    h.update(&sched.schedule.dt().to_le_bytes());
                    h.update(&sched.schedule.first_frame().to_le_bytes());
                    h.update(&sched.schedule.first_birth().to_le_bytes());
                    for n in sched.schedule.counts() {
                        h.update(&n.to_le_bytes());
                    }

                    h.update(&[u8::from(sched.projection.is_some())]);

                    if let Some(trails) = &sched.trails {
                        h.update(&trails.key);
                    }

                    if let Some(s) = &sched.stepped {
                        let numbers = s.position.iter().chain(&s.speed).flatten();
                        let numbers = numbers.chain(s.colour.iter().flatten());
                        for v in numbers.chain(&s.size).chain(&s.rotation) {
                            h.update(&v.to_le_bytes());
                        }
                        for id in &s.id {
                            h.update(&id.to_le_bytes());
                        }
                    }

                    h.update(&sched.input_from.unwrap_or(u32::MAX).to_le_bytes());
                    for from in &sched.ports_from {
                        h.update(&from.to_le_bytes());
                    }
                    h.update(&(sched.input.len() as u32).to_le_bytes());

                    broken |= sched.late_drive.is_some();
                    named::columns(&sched.input, &mut h);
                    for g in &sched.text {
                        for v in [g.origin, g.end, g.up].as_flattened() {
                            h.update(&v.to_le_bytes());
                        }
                        h.update(&g.word.to_le_bytes());
                        h.update(&g.line.to_le_bytes());
                    }
                    if let Some(label) = &sched.label {
                        h.update(&serde_json::to_vec(label).unwrap_or_default());
                    }

                    let mut outline = |contours: &[Vec<[f32; 2]>], extra: [f32; 2]| {
                        for v in extra {
                            h.update(&v.to_le_bytes());
                        }
                        for contour in contours {
                            h.update(&(contour.len() as u32).to_le_bytes());
                            for v in contour.as_flattened() {
                                h.update(&v.to_le_bytes());
                            }
                        }
                    };
                    for copy in sched.clone_shapes.iter().flat_map(|s| &s.copies) {
                        outline(&copy.contours, [copy.opacity; 2]);
                    }
                    if let Some(b) = &sched.boolean_shape {
                        outline(&b.own, b.size);
                        outline(&b.placed, [0.0; 2]);
                    }
                    for row in sched.projection.unwrap_or_default().m {
                        for v in row {
                            h.update(&v.to_le_bytes());
                        }
                    }
                }
                sched_i += 1;
            }
            if schema.matte.param().is_some() {
                if let Some(matte) = mattes.get(matte_i) {
                    broken |= matte.binds_a_picture();
                    matte.feed(&mut h);
                }
                matte_i += 1;
            }
            // The layer-input list moved onto the schema's own predicate when
            // Motion blur gained its Motion vectors row: an op
            // may take a layer input beside any other aux, so it is no longer
            // an AuxKind. A bound plate is a picture nobody named - it breaks
            // the chain exactly as a bound matte does.
            if lumit_core::fx::moments::takes_layer_pictures(resolved.def) {
                if let Some(input) = layer_inputs.get(dof_i) {
                    broken |= input.binds_a_picture();
                    input.feed(&mut h);
                }
                dof_i += 1;
            }
            if schema.match_name == lumit_core::comp_graph::NODE_GRAPH {
                broken = true;
            }

            if schema.match_name == lumit_core::roto::ROTO_BRUSH {
                if matches!(side.roto.get(roto_i), Some(Some(_))) {
                    broken = true;
                }
                roto_i += 1;
            }
            if lumit_core::planes::task_of_name(schema.match_name).is_some() {
                if matches!(side.planes.get(plane_i), Some(Some(_))) {
                    broken = true;
                }
                plane_i += 1;
            }
            match crate::gpufx::gpu_effect(schema.match_name).map(|g| g.aux()) {
                Some(AuxKind::Lut) => {
                    match tables.get(lut_i) {
                        Some(Some(ColourTable::Cube(lut))) => {
                            h.update(lut.path.as_bytes());
                            let mtime = lut
                                .mtime
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map_or(0, |d| d.as_nanos());
                            h.update(&mtime.to_le_bytes());
                        }
                        Some(Some(ColourTable::Ocio(o))) => {
                            h.update(&o.identity.to_le_bytes());
                        }
                        _ => {}
                    }
                    lut_i += 1;
                }
                Some(AuxKind::LensFile) => {
                    if let Some(Some((hash, _))) = flare_lens.get(flare_i) {
                        h.update(&hash.to_le_bytes());
                    }
                    flare_i += 1;
                }

                Some(AuxKind::Neighbours) => {
                    let name = schema.match_name;
                    broken |= has_neighbours
                        || name.starts_with(lumit_core::fx::builtins::OFX_MATCH_PREFIX)
                        || name.starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX);
                }
                Some(AuxKind::FlowField) => broken = true,
                Some(AuxKind::None) | None => {}
                Some(_) => broken = true,
            }
            if broken {
                return None;
            }
            let mut k = [0u8; 16];
            k.copy_from_slice(&h.clone().finalize().as_bytes()[..16]);
            Some(u128::from_le_bytes(k))
        })
        .collect()
}
