use super::*;

#[frb(ignore)]
pub(crate) fn info<'a>(
    project: Uuid,
    sources: &mut Sources<'a>,
    doc: &'a lumit_core::model::Document,
    comp: &lumit_core::model::Composition,
    layer: &Layer,
    range: Option<std::ops::Range<usize>>,
    controls: Option<&std::collections::BTreeSet<Uuid>>,
) -> BridgeLayerInfo {
    use lumit_core::model::LayerKind as K;

    let policy = crate::api::retime::policy(layer);
    let source_item = lumit_core::planes::sources::item(doc, layer);
    let clips: Vec<BridgeClip> = match &layer.kind {
        K::Sequence { clips } => range
            .and_then(|r| clips.get(r))
            .unwrap_or(clips)
            .iter()
            .map(|c| {
                bridge_clip(
                    sources,
                    doc,
                    comp,
                    layer,
                    c,
                    controls.is_none_or(|ids| ids.contains(&c.id)),
                )
            })
            .collect(),
        _ => Vec::new(),
    };

    let occupied = layer.occupied_span();
    let caption_row = lumit_core::captions::titles::has_captions(layer);
    BridgeLayerInfo {
        precomp_camera: crate::api::precomp_camera::selection(doc, layer),
        caption_row,
        reactions: super::reactions::reacting(layer),
        linked_colours: lumit_core::palette::links::live(doc, layer)
            .into_iter()
            .map(|link| crate::api::palettes::BridgeColourSpot {
                owner: link.owner,
                slot: link.slot,
            })
            .collect(),
        has_timeline_span: occupied.is_some(),
        name: layer.name.clone(),
        kind: bridge_kind(layer),
        source_sound: match &layer.kind {
            _ if layer.audio_only || layer.is_bus() => Some(true),
            K::Footage { .. } | K::Precomp { .. } => None,
            K::Sequence { clips } if clips.iter().any(|clip| clip.audible) => None,
            _ => Some(false),
        },
        switches: bridge_switches(layer),
        blend: lumit_core::model::BlendMode::ALL
            .iter()
            .position(|b| *b == layer.blend)
            .unwrap_or(0) as u32,
        span: BridgeSpan {
            in_point: rational_of(layer.in_point.0),
            out_point: rational_of(layer.out_point.0),
            start_offset: rational_of(layer.start_offset.0),
        },
        in_frame: occupied.map_or(0, |(start, _)| comp.frame_rate.frame_from(start)),
        out_frame: occupied.map_or(0, |(_, end)| comp.frame_rate.frame_from(end)),
        clips,
        parent: layer.parent,
        parent_name: layer.parent.and_then(|p| {
            comp.layers
                .iter()
                .find(|l| l.id == p)
                .map(|l| l.name.clone())
        }),
        transform: BridgeTransform::read_layer(doc, layer),
        axis_modes: BridgeAxisModes::of(layer.transform.axis_modes),
        effects: layer
            .effects
            .iter()
            .map(|e| {
                crate::api::effect::read_instance_info(
                    &crate::api::effect::with_live_inputs(e, doc),
                    layer.start_offset.0,
                    !layer.is_adjustment(),
                )
            })
            .collect(),
        styles: layer
            .styles
            .iter()
            .map(|s| {
                crate::api::effect::read_instance_info(
                    &crate::api::effect::with_live_inputs(s, doc),
                    layer.start_offset.0,
                    !layer.is_adjustment(),
                )
            })
            .collect(),
        drivers: layer
            .graph
            .nodes
            .iter()
            .map(|d| {
                crate::api::effect::BridgeEffectInstance::new(d.clone(), layer.start_offset.0)
                    .get_info()
            })
            .collect(),
        graph_inputs: match crate::api::template::copy::placed_template_of(doc, layer) {
            Some(comp) => {
                crate::api::template::copy::shown(doc, comp, layer.graph_inputs.as_ref(), layer.id)
                    .map(|inst| {
                        crate::api::effect::read_instance_info(
                            &inst,
                            layer.start_offset.0,
                            !layer.is_adjustment(),
                        )
                    })
            }
            None => layer.graph_inputs.as_ref().map(|inputs| {
                crate::api::effect::read_instance_info(
                    &crate::api::effect::with_live_inputs(inputs, doc),
                    layer.start_offset.0,
                    !layer.is_adjustment(),
                )
            }),
        },
        copy: crate::api::template::copy::placed_template_of(doc, layer).and_then(|comp| {
            crate::api::template::copy::bridge_copy(doc, comp, layer.graph_inputs.as_ref())
        }),
        materials: lumit_render::model_material::rows(doc, layer).map(|rows| {
            let read = |r| crate::api::effect::read_instance_info(r, layer.start_offset.0, true);
            rows.iter().map(read).collect()
        }),
        model_rows: crate::api::model_rows::read_model_rows(doc, layer),
        collapse_forced: lumit_core::model::collapse_state(
            doc,
            comp,
            layer,
            lumit_core::time::layer_time(layer.in_point.0.to_f64(), layer.start_offset.0),
        ) == lumit_core::model::CollapseState::Forced,
        label: layer.label,
        matte: layer.matte.as_ref().map(|m| BridgeMatte {
            layer: m.layer,
            luma: matches!(m.channel, lumit_core::model::MatteChannel::Luma),
            inverted: m.inverted,
        }),
        retime: layer
            .retime
            .as_ref()
            .map(|r| BridgeScalar::read_at(r, layer.start_offset.0)),
        pitch_follows_speed: layer.pitch_follows_speed,
        output: layer.audio_routes.output,
        sends: crate::api::routes::bridge_sends(layer),
        audio_gain_db: layer.audio_gain_db,
        automation_mode: crate::api::mixer::BridgeAutomationMode::of(layer.automation),
        solo_safe: layer.switches.solo_safe,
        duck: layer.duck.as_ref().map(crate::api::mixer::BridgeDuck::of),
        masks: layer
            .masks
            .iter()
            .map(|m| BridgeMask::read_at(m, layer.start_offset.0))
            .collect(),
        paint: layer
            .paint
            .iter()
            .map(|s| BridgeStroke::read_at(s, layer.start_offset.0))
            .collect(),
        puppet: layer
            .puppet
            .as_ref()
            .map(|p| BridgePuppet::read_at(p, layer.start_offset.0)),
        tracked_points: super::tracking::points(comp, layer),
        follows: super::tracking::follow(comp, layer),
        markers: layer
            .markers
            .iter()
            .map(|m| BridgeLayerMarker {
                marker: bridge_marker(m, comp.frame_rate),

                frame: comp.frame_rate.frame_at(CompTime(
                    layer
                        .start_offset
                        .0
                        .checked_add(m.time.0)
                        .unwrap_or(m.time.0),
                )),
            })
            .collect(),
        shape_contents: match &layer.kind {
            lumit_core::model::LayerKind::Shape { contents } => {
                crate::api::shape::read_entries(contents, layer.start_offset.0)
            }
            _ => Vec::new(),
        },
        interpolation: crate::api::retime::has_policy(layer)
            .then(|| crate::api::retime::BridgeRetimeInterp::read(policy)),
        flow: match policy {
            lumit_core::retime::Interpolation::Flow(p) => {
                Some(crate::api::retime::BridgeFlowParams::from_core(p))
            }
            _ => None,
        },
        flow_input_rate: BridgeScalar::read_at(
            match policy {
                lumit_core::retime::Interpolation::Flow(p) => &p.input_fps,
                _ => &ZERO_RATE,
            },
            layer.start_offset.0,
        ),

        track_corrected: lumit_core::track::has_correction(layer)
            || (lumit_core::track::wears_camera_track(layer)
                && comp.layers.iter().any(|l| {
                    matches!(
                        l.kind,
                        lumit_core::model::LayerKind::Camera {
                            solve_link: Some(tracked),
                            ..
                        } if tracked == layer.id
                    ) && lumit_core::track::has_correction(l)
                })),
        text_source: match &layer.kind {
            _ if caption_row => lumit_core::captions::titles::defaults(layer).map(|text| {
                crate::api::assets::BridgeTextDocument::read(&text, layer.start_offset.0)
            }),
            K::Text { document } => Some(crate::api::assets::BridgeTextDocument::read(
                document,
                layer.start_offset.0,
            )),
            _ => None,
        },
        solid_source: match layer.kind {
            K::Solid { def } => doc.solid(def).map(crate::api::assets::BridgeSolidDef::read),
            _ => None,
        },
        source: source_item.and_then(|id| {
            doc.item(id)
                .map(|item| crate::api::project_item::item_reference(project, item))
        }),

        source_size: match &layer.kind {
            K::Precomp { comp: inner } => {
                doc.comp(*inner)
                    .map(|c| crate::api::composition::BridgeCompSize {
                        width: c.width,
                        height: c.height,
                    })
            }
            K::Solid { def } => match doc.item(*def) {
                Some(lumit_core::model::ProjectItem::Solid(solid)) => {
                    Some(crate::api::composition::BridgeCompSize {
                        width: solid.width,
                        height: solid.height,
                    })
                }
                _ => None,
            },
            _ => None,
        },

        source_frames: match &layer.kind {
            K::Precomp { comp: inner } => doc
                .comp(*inner)
                .map(|c| comp.frame_rate.frame_at(CompTime(c.duration.0))),
            _ => None,
        },
        volume_db: BridgeScalar::read_at(&layer.volume_db, layer.start_offset.0),
        pan: BridgeScalar::read_at(&layer.pan, layer.start_offset.0),
        wired: !layer.graph.edges.is_empty(),
        camera: match &layer.kind {
            lumit_core::model::LayerKind::Camera { options, .. } => {
                Some(BridgeCameraSettings::of(options.settings()))
            }
            _ => None,
        },
        light: match &layer.kind {
            lumit_core::model::LayerKind::Light { light } => Some(BridgeLightSettings {
                in_air: light.haze.shows(),
                noisy: light.haze.noisy(),
                ..BridgeLightSettings::of(light.settings())
            }),
            _ => None,
        },
        material: crate::api::scene_layers::has_material(layer)
            .then(|| BridgeMaterialSettings::of(layer.transform.material.settings())),
        waveform_streams: (!layer.audio_streams.places().is_empty())
            .then(|| layer.audio_streams.places().to_vec()),
    }
}
