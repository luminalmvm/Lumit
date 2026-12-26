use super::*;

impl BridgeEffectInstance {
    /// Rust-side only (`frb(ignore)`): a handle is made *from a layer*, which is
    /// where the keyframe offset comes from. It was exposed to Dart and
    /// never called from there — an instance can only be got from the layer
    /// that owns it — and a Dart constructor with no layer would have no
    /// honest offset to take.
    #[frb(ignore)]
    pub fn new(effect: EffectInstance, offset: Rational) -> BridgeEffectInstance {
        // Give the staged copy every parameter its schema declares before the
        // frontend touches it. `instantiate` copies the schema at the
        // moment an effect is created and nothing has ever brought an older
        // instance up to a schema that grew afterwards, so a parameter added
        // later read as absent and refused writes — the row drew blank and the
        // control was dead. Filling here rather than in each accessor is what
        // makes that true for `get_info`, `get_value`, `get_parameters` and
        // `set_value` alike, since all four read this one field.
        //
        // This is a staged copy: `LayerReference::set_effects` is what commits,
        // so a filled parameter reaches the document only alongside an edit the
        // user actually made. An effect with no built-in schema (OFX, a
        // placeholder) is left exactly as it is.
        let mut effect = effect;
        lumit_core::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut effect));
        // And the rows this instance's *own* source declares (§1.5), so a
        // derived control is as live as a declared one: `get_value` answers it,
        // `set_value` writes it, and the commit is the ordinary one.
        let offered = fill_derived(&mut effect);
        BridgeEffectInstance {
            effect,
            offset,
            offered,
            picture: false,
        }
    }

    /// This handle, read off a layer that has a picture of its own when
    /// `picture` is set.
    #[frb(ignore)]
    pub(crate) fn on_picture(mut self, picture: bool) -> Self {
        self.picture = picture;
        self
    }

    /// One read for everything a card draws — see [`BridgeEffectInstanceInfo`].
    #[frb(sync)]
    pub fn get_info(&self) -> BridgeEffectInstanceInfo {
        read_instance_info(&self.effect, self.offset, self.picture)
    }

    /// This instance's own id — what the stack ops on
    /// [`crate::api::layer::LayerReference`] address it by.
    #[frb(sync)]
    pub fn id(&self) -> Uuid {
        self.effect.id
    }

    #[frb(sync)]
    pub fn name(&self) -> String {
        self.effect.effect.match_name.clone()
    }

    /// False when the effect is individually bypassed (docs/08 §1.5) — the state
    /// of the checkbox in its title bar.
    #[frb(sync)]
    pub fn enabled(&self) -> bool {
        self.effect.enabled
    }

    /// Stage the user's own name for this instance — an empty or
    /// whitespace name clears it back to the effect's label. Staging only, like
    /// `set_value`: `LayerReference::set_effects` is the commit.
    #[frb(sync)]
    pub fn set_custom_name(&mut self, name: String) {
        let trimmed = name.trim();
        self.effect.custom_name = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }

    /// Bypass or enable this instance on the **staged** copy, like
    /// `set_custom_name`. The commit is `LayerReference::set_graph` for a
    /// driver node, whose `B` badge this is; a stack effect has its own
    /// committing op (`LayerReference::set_effect_enabled`) and does not need
    /// this.
    #[frb(sync)]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.effect.enabled = enabled;
    }

    /// Whether the vector pair keyed by `stem` is chained. A stem this
    /// effect has no pair for is unlinked, never an error.
    #[frb(sync)]
    pub fn pair_linked(&self, stem: String) -> bool {
        self.effect.pair_linked(&stem)
    }

    /// Chain or unchain the vector pair keyed by `stem`, on the **staged**
    /// copy — `LayerReference::set_effects` is the commit, exactly as
    /// `set_custom_name` and `set_value` are, so a toggle is one op and one
    /// undo step like every other effect-stack edit.
    ///
    /// Answers whether anything moved, so a caller can skip a commit that
    /// would undo to itself. The proportional drag a chained pair takes is
    /// deliberately **not** here: it is UI-time arithmetic while a gesture is
    /// live, and the document's business is only which pairs are tied.
    #[frb(sync)]
    pub fn set_pair_linked(&mut self, stem: String, linked: bool) -> bool {
        self.effect.set_pair_linked(&stem, linked)
    }

    /// Every row **this instance** draws, in order: the rows its effect
    /// declares, then the rows its own state derives (docs/impl/custom-shader.md
    /// §1.5, docs/impl/effect-registry.md §4).
    ///
    /// The owed half of [`list_parameters`], which is keyed by match name and so
    /// can only ever answer the first half. For every effect but the Custom
    /// shader the two lists are the same list; for a Custom shader the tail is
    /// the uniforms the source it holds declares, and nothing downstream can
    /// tell a derived row from a declared one — same widgets, same keyframes,
    /// same expressions.
    ///
    /// **Not the panel's per-rebuild road.** The panel reads the declared half
    /// from its Dart-side memo and the derived half off
    /// [`BridgeEffectInstanceInfo::derived_params`], which it already holds; this
    /// is the one-piece answer for a caller that has a handle and no read model.
    #[frb(sync)]
    pub fn list_parameters(&self) -> Vec<BridgeParamInfo> {
        let Some(def) = Definition::get(&self.effect.effect.match_name) else {
            return Vec::new();
        };
        def.params()
            .map(|param| bridge_param(&param))
            .chain(def.derived(&self.effect).iter().map(bridge_derived_param))
            .collect()
    }

    /// What Sync and Remove would do to this instance, as it stands on this
    /// handle (docs/impl/custom-shader.md §1.5): the derived rows the document
    /// has not adopted, and the stored rows nothing names any more.
    ///
    /// Read on the gesture that draws the affordance, never per rebuild. The
    /// answer is about the **document**, not this copy: a row
    /// [`fill_derived`] put here at construction is still `new` until
    /// [`Self::sync_parameters`] says otherwise, and a source staged by
    /// [`Self::set_shader_source`] on this same handle counts as the instance's
    /// state, so the editor can ask what Apply will leave behind.
    ///
    /// An effect this build does not know answers nothing either way: with no
    /// declaration to hold the stored rows against, none of them is unused.
    #[frb(sync)]
    pub fn parameter_sync(&self) -> BridgeParamSync {
        let Some(def) = Definition::get(&self.effect.effect.match_name) else {
            return BridgeParamSync::default();
        };
        let derived = def.derived(&self.effect);
        let declared: std::collections::BTreeSet<_> = def.params().map(|row| row.id).collect();
        let names = |id: &str| declared.contains(id) || derived.iter().any(|p| p.id == id);
        let stored = |id: &str| !self.offered.iter().any(|o| o == id);
        BridgeParamSync {
            adds: derived
                .iter()
                .filter(|p| lumit_core::fx::builtins::default_param_value(&p.kind).is_some())
                .filter(|p| {
                    !self
                        .effect
                        .params
                        .iter()
                        .any(|have| have.id == p.id && stored(&have.id))
                })
                .map(|p| p.id.to_owned())
                .collect(),
            removes: self
                .effect
                .params
                .iter()
                .filter(|p| stored(&p.id) && !names(&p.id))
                .map(|p| {
                    let (keyframed, expression) = animation_of(p);
                    BridgeUnusedParam {
                        id: p.id.clone(),
                        keyframed,
                        expression,
                    }
                })
                .collect(),
        }
    }

    /// **Sync parameters** (registry §4 rule 2): adopt every row this
    /// instance's state derives and the document lacks, at its default, on
    /// the **staged** copy. `LayerReference::set_effects` is the commit, so the
    /// adoption is one `SetLayerEffects` and one undo step, and it is the
    /// user's act: nothing here runs on a read or on a render.
    ///
    /// Answers the ids adopted, in derived order — what the affordance
    /// reports. Empty when there was nothing to adopt, so a caller can skip a
    /// commit that would undo to itself. Rows the document already holds are
    /// untouched: their values are the document's, not the source's defaults.
    #[frb(sync)]
    pub fn sync_parameters(&mut self) -> Vec<String> {
        let adopted = self.parameter_sync().adds;
        self.drop_stale_offers();
        fill_derived(&mut self.effect);
        self.offered.clear();
        adopted
    }

    /// Forget the offered rows the instance's current state no longer derives.
    ///
    /// A source staged on this handle can stop naming a uniform the fill put
    /// here for the source before it. That row is neither the document's nor
    /// the new source's, and it must not ride the commit as if the user had
    /// asked for it — which is a different thing from rule 1: a row the
    /// **document** holds is never touched here.
    #[frb(ignore)]
    fn drop_stale_offers(&mut self) {
        if self.offered.is_empty() {
            return;
        }
        let derived_now: Vec<String> = Definition::get(&self.effect.effect.match_name)
            .map(|def| {
                def.derived(&self.effect)
                    .iter()
                    .map(|p| p.id.to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let offered = std::mem::take(&mut self.offered);
        self.effect
            .params
            .retain(|p| !offered.contains(&p.id) || derived_now.contains(&p.id));
        self.offered = offered
            .into_iter()
            .filter(|id| derived_now.contains(id))
            .collect();
    }

    /// **Remove unused parameters** (registry §4 rule 1): take away every
    /// stored row that neither the declaration nor the derivation names, on
    /// the **staged** copy, keyframes and expression and all.
    /// `LayerReference::set_effects` is the commit — one op, one undo step,
    /// which is also the way back.
    ///
    /// Deliberate by construction: it is the only road that removes a row, it
    /// runs on nobody's read, and [`Self::parameter_sync`] says beforehand
    /// what each removal will break. Answers the ids removed, in stored order.
    #[frb(sync)]
    pub fn remove_unused_parameters(&mut self) -> Vec<String> {
        let unused: Vec<String> = self
            .parameter_sync()
            .removes
            .into_iter()
            .map(|p| p.id)
            .collect();
        self.effect.params.retain(|p| !unused.contains(&p.id));
        unused
    }

    /// The WGSL text this instance holds, or `None` when it holds none
    /// (docs/impl/custom-shader.md §1.2).
    ///
    /// The source is **instance state, not a parameter**: `Value` is `Copy` and
    /// hashed field by field, a kilobyte of text is neither, and two shader
    /// sources cannot be interpolated. So it does not ride
    /// [`BridgeEffectInstanceInfo::values`] with the numbers; it is read here,
    /// on the gesture that opens an editor, rather than per rebuild.
    #[frb(sync)]
    pub fn shader_source(&self) -> Option<String> {
        lumit_core::fx::effects::custom_shader::source_of(&self.effect).map(str::to_owned)
    }

    /// Where the text came from, when it was loaded from a file — remembered for
    /// reload and **never read at render**: a project must be one file that opens
    /// on another machine.
    #[frb(sync)]
    pub fn shader_origin(&self) -> Option<String> {
        self.effect
            .extra
            .get(lumit_core::fx::effects::custom_shader::EXTRA_KEY)?
            .get("origin")?
            .as_str()
            .map(str::to_owned)
    }

    /// Stage this instance's shader source on the **staged** copy, exactly as
    /// `set_custom_name` and `set_value` do: `LayerReference::set_effects` is the
    /// commit, so a shader edit is one `SetLayerEffects` and one undo step like
    /// every other effect-stack edit.
    ///
    /// `origin` is the file the text was read from, or `None` for text the user
    /// typed — which is the honest answer once they have typed it, since it no
    /// longer says what that file says. An empty `source` clears the block back
    /// to a fresh instance: a passthrough with no badge.
    ///
    /// The rows the new source declares are **offered**, not adopted: the
    /// document keeps the values it has, an id that has gone keeps its row and
    /// its expression, and an id that is new draws at its default until the user
    /// touches it (§1.5).
    #[frb(sync)]
    pub fn set_shader_source(&mut self, source: String, origin: Option<String>) {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        if source.trim().is_empty() {
            self.effect.extra.remove(EXTRA_KEY);
            return;
        }
        let mut block = serde_json::Map::new();
        // Written from the first commit and read by nothing yet (§5): the day
        // `glsl-in` is turned on, an older project says which language its text
        // is in rather than being guessed at.
        block.insert("language".to_owned(), json!("wgsl"));
        block.insert("source".to_owned(), json!(source));
        if let Some(path) = origin {
            block.insert("origin".to_owned(), json!(path));
        }
        // Anything else already under the key — §4's `graph`, a field a newer
        // Lumit wrote — is kept: this call owns the text, not the block.
        if let Some(serde_json::Value::Object(had)) = self.effect.extra.get(EXTRA_KEY) {
            for (key, value) in had.iter().filter(|(key, _)| *key != "graph") {
                block.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
        self.effect
            .extra
            .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
        self.drop_stale_offers();
    }

    /// Whether this instance's shader will draw, and why not when it will not
    /// (docs/impl/custom-shader.md §2.1, §2.2).
    ///
    /// The per-instance answer the badge wears and the editor anchors its
    /// message to. `error` is `None` for a shader that compiles **and** for an
    /// instance with no source at all, because an effect the user has not filled
    /// in yet is a passthrough rather than a failure.
    #[frb(sync)]
    pub fn shader_status(&self) -> BridgeShaderStatus {
        BridgeShaderStatus {
            error: shader_error(&self.effect),
            // `program_of` is graph-aware (§4.1), so the notes are about the
            // text that will actually render whichever view authored it.
            notes: lumit_core::fx::effects::custom_shader::program_of(&self.effect)
                .map(|program| program.notes.clone())
                .unwrap_or_default(),
        }
    }

    /// The stored inner graph, as its JSON text, or `None` for a hand-written
    /// (or empty) shader (docs/impl/custom-shader.md §4, CS4).
    ///
    /// Read on the gesture that enters the graph, never per rebuild — the same
    /// contract `shader_source` has, and for the same reason.
    #[frb(sync)]
    pub fn shader_graph(&self) -> Option<String> {
        lumit_core::fx::effects::custom_shader::graph_of(&self.effect)
            .map(std::string::ToString::to_string)
    }

    /// Stage a whole inner graph on this instance (§4.1, CS4), exactly as
    /// `set_shader_source` stages text: `LayerReference::set_effects` is the
    /// commit, so a graph edit is one `SetLayerEffects` and one undo step.
    ///
    /// The graph becomes master. When it compiles, the compiled WGSL is written
    /// into `source` in the same staging — the cached text §4.1 keeps so a
    /// build that cannot compile the graph can still render it — and `origin`
    /// is dropped, the text no longer being any file's. When it does not
    /// compile, the graph is stored anyway with the last text left standing:
    /// being broken is a normal state to pass through, and the badge says so.
    ///
    /// # Errors
    /// [`BridgeError::InvalidShaderGraph`] when the text is not a graph
    /// document at all — a caller bug, not a user state.
    #[frb(sync)]
    pub fn set_shader_graph(&mut self, graph: String) -> Result<(), BridgeError> {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        let parsed: serde_json::Value =
            serde_json::from_str(&graph).map_err(|_| BridgeError::InvalidShaderGraph)?;
        if serde_json::from_value::<lumit_core::fx::shader::graph::ShaderGraph>(parsed.clone())
            .is_err()
        {
            return Err(BridgeError::InvalidShaderGraph);
        }
        let compiled = lumit_core::fx::shader::compile::source_for(&parsed).ok();
        let mut block = match self.effect.extra.remove(EXTRA_KEY) {
            Some(serde_json::Value::Object(had)) => had,
            _ => serde_json::Map::new(),
        };
        block.insert("language".to_owned(), json!("wgsl"));
        block.insert("graph".to_owned(), parsed);
        if let Some(text) = compiled {
            block.insert("source".to_owned(), json!(text));
            block.remove("origin");
        }
        self.effect
            .extra
            .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
        Ok(())
    }

    /// Detach the inner graph (§4.1): keep the compiled text, drop the `graph`
    /// key, and leave an ordinary hand-written shader behind. One staged edit,
    /// committed with the stack, so it is one undo step — and it is not
    /// reversible by another button, which is the honest shape: the graph is
    /// gone because the user said so.
    #[frb(sync)]
    pub fn detach_shader_graph(&mut self) {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        let Some(serde_json::Value::Object(block)) = self.effect.extra.get_mut(EXTRA_KEY) else {
            return;
        };
        // The kept text is compiled afresh rather than trusted from the cache
        // field (§4.1 — the cached text is a convenience, not an authority).
        let compiled = block
            .get("graph")
            .and_then(|g| lumit_core::fx::shader::compile::source_for(g).ok());
        if let Some(text) = compiled {
            block.insert("source".to_owned(), json!(text));
        }
        block.remove("graph");
    }

    /// The text an Expression box runs, empty for a fresh one. Read when its
    /// editor opens, never in a rebuild.
    #[frb(sync)]
    pub fn expression_source(&self) -> String {
        lumit_core::fx::drivers::expression::source_of(&self.effect).to_owned()
    }

    /// Stage new text on an Expression box. The graph's own commit writes it, so
    /// an edit is one undo step.
    #[frb(sync)]
    pub fn set_expression_source(&mut self, source: String) {
        lumit_core::fx::drivers::expression::set_source(&mut self.effect, &source);
    }

    /// The language an Expression box's text is written in. Rhai for every
    /// other instance, which holds no text.
    #[frb(sync)]
    pub fn expression_language(&self) -> BridgeExpressionLanguage {
        BridgeExpressionLanguage::of(lumit_core::fx::drivers::expression::language_of(
            &self.effect,
        ))
    }

    /// Stage a change of the language an Expression box's text is written in,
    /// beside [`Self::set_expression_source`] and committed the same way.
    #[frb(sync)]
    pub fn set_expression_language(&mut self, language: BridgeExpressionLanguage) {
        lumit_core::fx::drivers::expression::set_language(&mut self.effect, language.read());
    }

    /// Stage one more number input on an Expression box and answer its name,
    /// which is the word the expression reads it by. `None` when the box holds
    /// as many as it can. The graph's own commit writes it.
    #[frb(sync)]
    pub fn add_expression_input(&mut self) -> Option<String> {
        let name = lumit_core::fx::drivers::expression::add_input(&mut self.effect)?;
        self.offered.extend(fill_derived(&mut self.effect));
        Some(name.to_owned())
    }

    /// Stage the removal of an Expression box's last input and answer its
    /// name, so the caller can take its wire off in the same commit. `None`
    /// for a box with no inputs.
    #[frb(sync)]
    pub fn remove_expression_input(&mut self) -> Option<String> {
        let name = lumit_core::fx::drivers::expression::remove_input(&mut self.effect)?;
        self.offered.retain(|id| id != name);
        Some(name.to_owned())
    }

    /// The node graph composition this instance applies, for a **Node graph**
    /// effect, and `None` for every other effect and for one nobody has bound.
    ///
    /// What the Effect controls card draws in its header and what its Open
    /// action fronts. An id rather than a reference, because the card already
    /// holds the project it is looking at.
    #[frb(sync)]
    pub fn node_graph_comp_id(&self) -> Option<Uuid> {
        lumit_core::fx::effects::node_graph::comp_of(&self.effect)
    }

    /// The instance as the **commit** takes it: every row the document holds
    /// or the user has written to, and none of the rows [`fill_derived`] put
    /// here that nobody has touched. Those are offered, and rule 2 (registry
    /// §4) says adopting one is an act — a write to it, or
    /// [`Self::sync_parameters`] — not a side effect of committing something
    /// else. `get_info` still draws them, at their defaults, off the copy that
    /// keeps them.
    #[frb(ignore)]
    pub fn get_effects(&self) -> EffectInstance {
        let mut effect = self.effect.clone();
        if !self.offered.is_empty() {
            effect.params.retain(|p| !self.offered.contains(&p.id));
        }
        effect
    }

    #[frb(sync)]
    pub fn serialize(&self) -> String {
        let serialized = json!(&self.effect);
        serialized.to_string()
    }

    #[frb(sync)]
    pub fn get_parameters(&self) -> Vec<String> {
        self.effect
            .params
            .iter()
            .map(|f| f.id.to_string())
            .collect()
    }

    /// A parameter's value, whatever kind it is. An unknown `id` is an error;
    /// every parameter an instance actually carries is expressible, so there is
    /// no "cannot represent this one" answer any more.
    #[frb(sync)]
    pub fn get_value(&self, id: String) -> Result<BridgeEffectValue, BridgeError> {
        Ok(BridgeEffectValue::read_at(self.param(&id)?, self.offset))
    }

    /// Overwrite a parameter on this staged copy. Nothing is committed — see the
    /// type's own documentation; `LayerReference::set_effects` is the commit.
    ///
    /// Refused when `value` is of a different kind from the parameter, so a
    /// control can never quietly change what a parameter *is*.
    ///
    /// **The hard range is enforced here, not in the panel** (docs/08 §1.2).
    /// Every way a number reaches an effect parameter — typed, scrubbed,
    /// dragged in the graph editor, picked off the Viewer, wired from a node,
    /// pasted, loaded from a preset — passes through this one call, and both the
    /// preview and the commit stage through it, so clamping once here is what
    /// makes the picture a scrub shows and the value it lands on the same number.
    /// A control that also clamps its own reading is agreeing with the engine,
    /// not deciding for it; a control that forgets to can no longer render a
    /// value the parameter does not have.
    #[frb(sync)]
    pub fn set_value(&mut self, id: String, value: BridgeEffectValue) -> Result<(), BridgeError> {
        // An effect this build does not know has no schema to consult, so its
        // parameters stay unbounded rather than refused: a project carrying one
        // still opens and still edits, exactly as `list_parameters` allows.
        let kind = Definition::get(&self.effect.effect.match_name)
            .and_then(|def| def.params().find(|row| row.id == id).map(|row| row.kind));
        let bounds = kind.as_ref().map_or((None, None), hard_bounds);

        // Every parameter the schema declares is already present: `new` fills
        // the staged copy. A name that is still missing is one no schema
        // declares — a caller bug, not an old project — and stays refused.
        let offset = self.offset;
        let param = self
            .effect
            .params
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(BridgeError::InvalidParam)?;
        use lumit_core::expression::script::SLOT_KEY;
        let noted = |p: &lumit_core::anim::Property| p.extra.contains_key(SLOT_KEY);
        let fresh = match &param.value {
            EffectValue::Float(p) => !noted(p),
            EffectValue::Colour(channels) => !channels.iter().any(noted),
            _ => true,
        };

        value.write_at(param, offset, bounds)?;
        // A typed text is held to its cap here, as a number is to its range.
        if let (Some(lumit_core::fx::schema::ParamKind::Text { .. }), EffectValue::Text(text)) =
            (kind, &mut param.value)
        {
            text.truncate(lumit_core::fx::params::capped_text(text).len());
        }
        // A new expression on half of a point reads the whole point.
        if fresh {
            lumit_core::expression::note_effect_point(&mut self.effect, &id);
        }
        // Writing to an offered row is the act that adopts it (§1.5): from
        // here it rides the commit like every row the document holds.
        self.offered.retain(|o| *o != id);
        Ok(())
    }

    #[frb(ignore)]
    fn param(&self, id: &str) -> Result<&EffectParam, BridgeError> {
        self.effect
            .params
            .iter()
            .find(|p| p.id == id)
            .ok_or(BridgeError::InvalidParam)
    }
}
