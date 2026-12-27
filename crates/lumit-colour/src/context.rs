use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::config::Config;
use crate::error::{ColourError, Result};

const PASSES: usize = 16;
const LONGEST: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct Context {
    declared: bool,
    vars: BTreeMap<String, String>,
}

impl Context {
    pub(crate) fn from_config(declared: Option<Vec<(String, String)>>) -> Self {
        Self {
            declared: declared.is_some(),
            vars: declared.unwrap_or_default().into_iter().collect(),
        }
    }

    pub(crate) fn read_process_environment(&mut self) {
        self.overlay(
            |name| std::env::var(name).ok(),
            || {
                std::env::vars_os()
                    .filter_map(|(name, value)| {
                        Some((name.into_string().ok()?, value.into_string().ok()?))
                    })
                    .collect()
            },
        );
    }

    fn overlay(
        &mut self,
        lookup: impl Fn(&str) -> Option<String>,
        all: impl FnOnce() -> BTreeMap<String, String>,
    ) {
        if !self.declared {
            self.vars = all();
            return;
        }
        for (name, value) in &mut self.vars {
            if let Some(set) = lookup(name) {
                *value = set;
            }
        }
    }

    fn expand(&self, text: &str) -> Result<String> {
        let unresolved = || ColourError::ContextVariable {
            path: text.to_string(),
        };
        let mut names: Vec<(&String, &String)> = self
            .vars
            .iter()
            .filter(|(name, _)| !name.is_empty())
            .collect();
        names.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(b.0)));
        let mut out = text.to_string();
        for _ in 0..=PASSES {
            if !out.contains(['$', '%']) {
                return Ok(out);
            }
            let next = names.iter().fold(out.clone(), |s, (name, value)| {
                s.replace(&format!("${{{name}}}"), value)
                    .replace(&format!("${name}"), value)
                    .replace(&format!("%{name}%"), value)
            });
            if next == out || next.len() > LONGEST {
                return Err(unresolved());
            }
            out = next;
        }
        Err(unresolved())
    }
}

impl Config {
    pub fn resolve_lut_path(&self, src: &str) -> Result<PathBuf> {
        let src = self.context.expand(src)?;
        for entry in &self.search_paths {
            let Ok(entry) = self.context.expand(entry) else {
                continue;
            };
            if !lumit_core::connections::allowed(&entry) || !lumit_core::connections::allowed(&src)
            {
                continue;
            }
            let candidate = self.dir.join(entry).join(&src);
            if lumit_core::connections::permits(&candidate) && candidate.is_file() {
                return Ok(candidate);
            }
        }
        Err(ColourError::LutFileNotFound { name: src })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_process_environment_overrides_the_config_and_fills_the_path() {
        let mut context = Context::from_config(Some(vec![
            ("SHOT".into(), "sh010".into()),
            ("SHOTNAME".into(), "plate".into()),
            ("SEQ".into(), "sq01".into()),
        ]));
        context.overlay(
            |name| (name == "SHOT").then(|| "sh020".to_string()),
            BTreeMap::new,
        );
        assert_eq!(
            context.expand("${SEQ}/$SHOTNAME_$SHOT/%SEQ%.cube").unwrap(),
            "sq01/plate_sh020/sq01.cube"
        );
        assert!(matches!(
            context.expand("$TAKE/grade.cube"),
            Err(ColourError::ContextVariable { .. })
        ));
    }
}
