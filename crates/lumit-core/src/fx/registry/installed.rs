use super::{Catalogue, EffectDef};

impl Catalogue {
    pub fn replace_registered(
        &self,
        replace: impl Fn(&str) -> bool,
        defs: Vec<&'static dyn EffectDef>,
    ) {
        let mut extra = self
            .extra
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        extra.retain(|d| !replace(d.schema().match_name));
        extra.extend(defs);
    }

    pub fn remove_registered(&self, name: &str) {
        if let Ok(mut extra) = self.extra.write() {
            extra.retain(|def| def.schema().match_name != name);
        }
    }
}
