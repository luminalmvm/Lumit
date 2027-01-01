use super::*;

/// A host that answers for a plugin the user has switched off.
///
/// The gate is read per render rather than baked in at scan time, because a
/// plugin may be switched off while a comp is open: the frame that follows must
/// be identity and badged, not the plugin's work.
pub(super) struct Gated {
    pub(super) identifier: String,
    pub(super) inner: Arc<dyn PluginHost>,
}

impl PluginHost for Gated {
    fn render(
        &self,
        inst: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
    ) -> Rendering {
        self.render_inputs(inst, time, params, source, neighbours, None)
    }

    fn render_shared(
        &self,
        id: Uuid,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        if self.switched_off() {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.render_shared(id, time, params, planes)
    }

    fn render_inputs(
        &self,
        inst: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        if is_disabled(&self.identifier) {
            return Rendering {
                frame: source,
                error: Some(DISABLED_REASON.to_owned()),
            };
        }
        self.inner
            .render_inputs(inst, time, params, source, neighbours, target)
    }

    fn frames_needed(&self, inst: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>> {
        if is_disabled(&self.identifier) {
            return None;
        }
        self.inner.frames_needed(inst, time, params)
    }

    fn press(
        &self,
        inst: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String> {
        if is_disabled(&self.identifier) {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.press(inst, time, params, name, source)
    }

    fn settle(
        &self,
        inst: Uuid,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        if is_disabled(&self.identifier) {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.settle(inst, made_with, handed)
    }

    fn switched_off(&self) -> bool {
        is_disabled(&self.identifier)
    }
}
