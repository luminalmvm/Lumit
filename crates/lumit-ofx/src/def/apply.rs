use super::*;
use half::slice::HalfFloatSliceExt;
use lumit_core::fx::registry::working;
use lumit_core::sequence::transition::edge;
use std::time::Instant;

impl edge::Plugin for OfxEffectDef {
    fn progress_row(&self) -> &str {
        self.routes
            .iter()
            .find(|r| r.name == "Transition")
            .map_or("Transition", |r| r.row)
    }

    fn render_pair(&self, pair: edge::Pair<'_>) -> Result<Vec<half::f16>, String> {
        let (w, h) = pair.size;
        let snapshot = self.transition_snapshot(pair.effect, pair.local, pair.progress);
        let pack = |p| {
            Frame16::from_pixels(w as usize, h as usize, p).map_err(|status| format!("{status:?}"))
        };
        let rendered = self.host.render_inputs(
            pair.effect.id,
            pair.frame,
            &snapshot,
            pack(pair.from)?,
            &[],
            Some(pack(pair.to)?),
        );
        if let Some(error) = rendered.error {
            return Err(error);
        }
        Ok(rendered.frame.into_pixels())
    }
}

impl OfxEffectDef {
    fn transition_snapshot(
        &self,
        effect: &EffectInstance,
        local: f64,
        progress: f64,
    ) -> ParamSnapshot {
        let mut snapshot = self.snapshot_of(effect, local);
        snapshot.set(
            "Transition",
            PropValue::Double(vec![progress.clamp(0., 1.)]),
        );
        snapshot
    }

    fn draw(
        &self,
        inst: Uuid,
        lt: f64,
        p: Params<'_>,
        source: Frame16,
        frames: &[(i32, Frame16)],
    ) -> Rendering {
        let snapshot = self.snapshot(p);
        self.host
            .render(inst, frame_in_bag(p, lt), &snapshot, source, frames)
    }
}

type FrameKey = (Uuid, (u32, u32));

#[derive(Default)]
pub(super) struct Retries(BTreeMap<FrameKey, Instant>);

impl Retries {
    fn ready(&self, key: FrameKey) -> bool {
        self.0
            .get(&key)
            .is_none_or(|after| Instant::now() >= *after)
    }

    fn record(&mut self, key: FrameKey, shared: bool) {
        if shared {
            self.0.remove(&key);
        } else if let Some(after) = self.0.get_mut(&key) {
            *after = Instant::now() + Duration::from_secs(60);
        } else {
            if self.0.len() >= crate::kept::MOST {
                if let Some((&oldest, _)) = self.0.iter().min_by_key(|(_, after)| *after) {
                    self.0.remove(&oldest);
                }
            }
            self.0.insert(key, Instant::now());
        }
    }
}

impl EffectDef for OfxEffectDef {
    fn device_pass(&self, instance: Uuid, size: (u32, u32)) -> Option<&dyn working::DevicePass> {
        let path = crate::gpu::path_of(&self.plugin.0, self.plugin.1);
        if !cfg!(windows) || self.switched_off() || path != Some(crate::gpu::GpuApi::Cuda) {
            return None;
        }
        self.shared_retry
            .lock()
            .ready((instance, size))
            .then_some(self)
    }

    fn apply_working(&self, frame: working::Frame<'_>) -> Result<Vec<half::f16>, String> {
        let (w, h) = frame.size;
        let pack = |p| {
            Frame16::from_pixels(w as usize, h as usize, p).map_err(|status| format!("{status:?}"))
        };
        let source = pack(frame.pixels)?;
        let neighbours = frame
            .neighbours
            .into_iter()
            .map(|(i, p)| pack(p).map(|p| (i, p)))
            .collect::<Result<Vec<_>, _>>()?;
        let rendered = self.draw(
            frame.instance,
            frame.local,
            frame.params,
            source,
            &neighbours,
        );
        if let Some(why) = rendered.error {
            return Err(why);
        }
        Ok(rendered.frame.into_pixels())
    }

    fn transition(&self) -> Option<&dyn edge::Plugin> {
        self.transition.then_some(self)
    }

    fn switched_off(&self) -> bool {
        self.host.switched_off()
    }
    fn schema(&self) -> &'static EffectSchema {
        self.schema
    }

    fn fit_to_frame(&self, fresh: &mut EffectInstance, width: f64, height: f64) {
        fit::to_frame(&self.routes, fresh, width, height);
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        self.apply_cpu_at(Uuid::nil(), 0.0, rgba, w, h, p);
    }

    fn apply_cpu_at(&self, inst: Uuid, lt: f64, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        self.apply_cpu_temporal(inst, lt, rgba, w, h, p, &[]);
    }

    fn apply_cpu_temporal(
        &self,
        inst: Uuid,
        lt: f64,
        rgba: &mut [f32],
        w: u32,
        h: u32,
        p: Params<'_>,
        neighbours: &[(i32, &[f32])],
    ) {
        let expected = (w as usize) * (h as usize) * 4;
        if w == 0 || h == 0 || rgba.len() < expected {
            return;
        }
        let Ok(source) = Frame16::from_f32(w as usize, h as usize, &rgba[..expected]) else {
            return;
        };
        // A neighbour of another size is one the plugin could not compare
        // with the frame in hand, and is left out: for that time the plugin
        // gets the frame in hand, the spec's answer to a frame the host has
        // not got.
        let frames: Vec<(i32, Frame16)> = neighbours
            .iter()
            .filter(|(_, pixels)| pixels.len() == expected)
            .filter_map(|(offset, pixels)| {
                let frame = Frame16::from_f32(w as usize, h as usize, pixels).ok()?;
                Some((*offset, frame))
            })
            .collect();
        let rendered = self.draw(inst, lt, p, source, &frames);
        let failed = rendered.error.is_some();
        LAST_ERROR.with(|slot| *slot.borrow_mut() = rendered.error);
        if failed {
            // **Identity, byte for byte**. A failed render hands back the
            // input, and the input is already in `rgba` — writing it again
            // would put it through the fp16 boundary for nothing, and a
            // disabled plugin would then change the picture very slightly,
            // which is the one thing "renders as identity" must not mean.
            return;
        }
        if rendered.frame.pixels().len() == expected {
            rendered
                .frame
                .pixels()
                .convert_to_f32_slice(&mut rgba[..expected]);
        }
    }

    /// Asked with the instance's own values, since a plugin's window can
    /// follow its settings and the declared defaults would answer for a
    /// different effect.
    fn frames_needed(&self, inst: &EffectInstance, frame: f64) -> Option<Vec<i32>> {
        self.frames_needed_at(inst, frame, 1.0)
    }

    fn frames_needed_at(&self, inst: &EffectInstance, frame: f64, fps: f64) -> Option<Vec<i32>> {
        if !self.schema.traits.temporal.iter().any(|&v| v != 0) {
            return None;
        }
        let params = self.snapshot_of(inst, if fps > 0.0 { frame / fps } else { frame });
        self.host.frames_needed(inst.id, frame, &params)
    }

    fn build(&self) -> u64 {
        self.build
    }

    fn last_error(&self) -> Option<String> {
        LAST_ERROR.with(|slot| slot.borrow_mut().take())
    }

    fn row_state(&self, inst: &EffectInstance) -> RowState {
        let Some(state) = inst.plugin_state.as_ref() else {
            return self.described.clone();
        };
        let hash = hash_of(state.as_bytes());
        let mut table = ROWS.lock();
        if let Some((seen, rows)) = table.get(&inst.id) {
            if *seen == hash {
                return rows.clone();
            }
        }
        let rows = inst
            .plugin_state_bytes()
            .and_then(|bytes| unpack(&bytes))
            .and_then(|kept| kept.controls)
            .map_or_else(
                || self.described.clone(),
                |controls| self.rows_of(&controls),
            );
        table.insert(inst.id, (hash, rows.clone()));
        rows
    }

    /// The plugin is made holding what the document held before the edit, so
    /// an edit that is the first thing to reach it is still told as one.
    // ponytail: the rows are read at time nought. A row with keys is not told
    // either way, so this only matters to a plugin that reads the time itself.
    fn settle(&self, before: Option<&EffectInstance>, after: &EffectInstance) -> Option<Pressed> {
        let handed = self.snapshot_of(after, 0.0);
        let made_with = before.map_or_else(|| handed.clone(), |inst| self.snapshot_of(inst, 0.0));
        settling::settle(self, made_with, handed, before, after)
    }

    fn frame_payload(
        &self,
        cx: &ResolveCx<'_>,
    ) -> Option<Arc<lumit_core::fx::params::FramePayload>> {
        let state = cx.inst.plugin_state_bytes().unwrap_or_default();
        let motion = self.motion(cx);
        if state.is_empty() && motion.is_none() {
            return None;
        }
        Some(Arc::new(lumit_core::fx::params::FramePayload {
            state,
            motion,
        }))
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        if self.switched_off() {
            push(DERIVED_OFF, Value::Bool(true));
        }
        files::into_bag(&self.routes, cx.inst, cx.lt, push);
        let (identifier, version) = &self.plugin;
        let path = crate::gpu::path_of(identifier, *version);
        push(DERIVED_PATH, Value::Int(crate::gpu::GpuApi::key(path)));
        let fps = cx
            .context
            .comp
            .and_then(|id| cx.context.document.comp(id))
            .map(|comp| comp.drawn_rate().fps());
        if let Some(fps) = fps {
            push(DERIVED_FRAME, Value::Int((cx.lt * fps).round() as i32));
        }
        if cx.inst.params.iter().any(|param| moves(&param.value)) {
            push(DERIVED_PX_SCALE, Value::Float(cx.px_scale));
        }
        for (route, id) in self.routes.iter().zip(&self.quiet_ids) {
            let moving = cx
                .inst
                .params
                .iter()
                .find(|param| param.id == route.row)
                .is_some_and(|param| moves(&param.value));
            if moving {
                push(*id, Value::Bool(true));
            }
        }
    }

    fn press(
        &self,
        inst: &EffectInstance,
        lt: f64,
        name: &str,
        source: &PressFrame<'_>,
    ) -> Result<Pressed, String> {
        let route = self
            .routes
            .iter()
            .find(|route| route.row == name && route.param_type == param_types::PUSH_BUTTON)
            .ok_or_else(|| format!("the plugin has no button called {name}"))?;
        let before = self.snapshot_of(inst, lt);
        let frame = frame_of(source)?;
        let after = self.host.press(inst.id, lt, &before, &route.name, frame)?;
        Ok(self.kept_from(&before, &after))
    }
}

impl working::DevicePass for OfxEffectDef {
    fn render_shared(
        &self,
        job: working::Operation<'_>,
        planes: &working::Shared,
    ) -> Result<Option<usize>, String> {
        let (id, time, params) = match job {
            working::Operation::Filter {
                instance,
                local,
                params,
            } => (instance, frame_in_bag(params, local), self.snapshot(params)),
            working::Operation::Transition {
                effect,
                local,
                frame,
                progress,
            } => (
                effect.id,
                frame,
                self.transition_snapshot(effect, local, progress),
            ),
        };
        let result = self.host.render_shared(id, time, &params, planes)?;
        self.shared_retry
            .lock()
            .record((id, planes.size), result.is_some());
        Ok(result)
    }
}
