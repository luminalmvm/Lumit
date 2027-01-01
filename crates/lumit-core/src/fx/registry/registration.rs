use super::{Catalogue, EffectDef};

impl Catalogue {
    pub const fn new(defs: &'static [&'static dyn EffectDef]) -> Self {
        Self {
            defs,
            builtins_by_name: std::sync::OnceLock::new(),
            extra: std::sync::RwLock::new(Vec::new()),
            audio: std::sync::RwLock::new(std::collections::BTreeMap::new()),
        }
    }

    /// Add a definition discovered at run time.
    ///
    /// `false` — and nothing added — when the catalogue already answers to that
    /// `match_name`, whether from the built-in list or from an earlier scan. A
    /// second registration of the same plugin is a rescan, not a second effect,
    /// and two entries under one name would make which of them renders depend
    /// on the order of a directory listing.
    ///
    pub fn register(&self, def: &'static dyn EffectDef) -> bool {
        let name = def.schema().match_name;
        let Ok(mut extra) = self.extra.write() else {
            // A poisoned lock means a panic in another thread while it held the
            // write half. Engine crates do not panic (docs/14 §4); refusing the
            // registration is the quiet answer, never a second panic here.
            return false;
        };
        if self.defs.iter().any(|d| d.schema().match_name == name)
            || extra.iter().any(|d| d.schema().match_name == name)
        {
            return false;
        }
        extra.push(def);
        true
    }

    /// The definition named `match_name`, or `None` for a name this build does
    /// not know — an unknown effect is preserved as an inert placeholder, never
    /// an error (docs/08 §5).
    pub fn get(&self, match_name: &str) -> Option<&'static dyn EffectDef> {
        self.builtins_by_name
            .get_or_init(|| {
                let mut index = std::collections::HashMap::with_capacity(self.defs.len());
                for &def in self.defs {
                    index.entry(def.schema().match_name).or_insert(def);
                }
                index
            })
            .get(match_name)
            .copied()
            .or_else(|| {
                let extra = self.extra.read().ok()?;
                let named = |name: &str| {
                    extra
                        .iter()
                        .copied()
                        .find(|d| d.schema().match_name == name)
                };
                named(match_name)
                    .or_else(|| named(&crate::fx::catalogue::other_vst3_name(match_name)?))
            })
    }

    /// Every definition: the built-ins in catalogue order, then whatever
    /// registered at run time, in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &'static dyn EffectDef> + '_ {
        self.defs.iter().copied().chain(self.registered())
    }

    /// The **built-ins only**, in catalogue order.
    ///
    /// For the rules that are statements about Lumit's own declarations rather
    /// than about effects in general: that every effect of ours carries a Matte
    /// row, that a Mix row comes with a Blend, that a per cent is never
    /// a disguised distance. A plugin's rows are its own (docs/12 §2.2)
    /// and were written by somebody who never read those conventions, so judging
    /// them by ours would fail the build for somebody else's taste.
    pub fn builtins(&self) -> impl Iterator<Item = &'static dyn EffectDef> + '_ {
        self.defs.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.defs.len() + self.registered().len()
    }

    /// Whether the catalogue is empty (it never is; the method exists so `len`
    /// does not draw a clippy warning).
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty() && self.registered().is_empty()
    }

    /// The run-time half, copied out. A `Vec` of thin pointers rather than a
    /// borrow of the guard, because the callers above want an iterator that
    /// outlives the read and the list is a handful of entries.
    fn registered(&self) -> Vec<&'static dyn EffectDef> {
        self.extra
            .read()
            .map(|list| list.clone())
            .unwrap_or_default()
    }
}
