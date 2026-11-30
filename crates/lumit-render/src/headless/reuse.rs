use super::HeadlessRenderer;

impl HeadlessRenderer {
    pub fn file_repeated_effect_outputs(&mut self, on: bool) {
        if let Some(parts) = self.parts.as_ref() {
            parts.fx_cache.borrow_mut().file_repeats(on);
        }
    }
}
