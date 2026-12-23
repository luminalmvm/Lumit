use super::HeadlessRenderer;

impl HeadlessRenderer {
    #[must_use]
    pub fn effects_preparing(&self) -> bool {
        self.parts.as_ref().is_some_and(|parts| {
            parts
                .fx_all()
                .any(lumit_gpu::fx::FxEngine::effects_preparing)
        })
    }

    pub fn file_repeated_effect_outputs(&mut self, on: bool) {
        let on = on && cfg!(not(target_arch = "wasm32"));
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().file_repeats(on);
        }
    }
}
