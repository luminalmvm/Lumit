use super::*;

#[derive(Clone, Copy)]
pub(crate) struct SpeedEnd {
    pub time: f64,
    pub source: f64,
    pub speed: f64,
}

impl Clip {
    fn ramp_property(&self, v0: Rational, v1: Rational) -> Option<(Property, Rational)> {
        let d = self.place_duration;
        let mean = v0
            .checked_add(v1)
            .ok()?
            .checked_div(Rational::new(2, 1).ok()?)
            .ok()?;
        let source_out = self.source_in.checked_add(mean.checked_mul(d).ok()?).ok()?;
        let chord = if d > Rational::ZERO {
            source_out
                .checked_sub(self.source_in)
                .ok()?
                .checked_div(d)
                .ok()?
                .to_f64()
        } else {
            0.0
        };

        let side = |v: Rational| {
            if (v.to_f64() - chord).abs() < 1e-12 {
                SideInterp::Linear
            } else {
                SideInterp::Bezier {
                    speed: v.to_f64(),
                    influence: 1.0 / 3.0,
                }
            }
        };
        Some((
            Property {
                animation: Animation::Keyframed(vec![
                    Keyframe {
                        time: Rational::ZERO,
                        value: self.source_in.to_f64(),
                        interp_in: SideInterp::Linear,
                        interp_out: side(v0),
                    },
                    Keyframe {
                        time: d,
                        value: source_out.to_f64(),
                        interp_in: side(v1),
                        interp_out: SideInterp::Linear,
                    },
                ]),
                extra: serde_json::Map::new(),
            },
            source_out,
        ))
    }

    pub fn set_speed(&mut self, start: Rational, end: Rational) -> Option<()> {
        let normal = Rational::new(1, 1).ok()?;
        let mut next = self.clone();
        if (next.source_out < next.source_in) != start.checked_add(end).ok()?.is_negative() {
            next.source_in = next.source_out;
        }
        if start == normal && end == normal {
            next.source_out = next.source_in.checked_add(next.place_duration).ok()?;
            next.retime = None;
        } else {
            let (retime, source_out) = next.ramp_property(start, end)?;
            next.retime = Some(retime);
            next.source_out = source_out;
        }
        *self = next;
        Some(())
    }

    pub fn with_ramp(&self, v0: Rational, v1: Rational) -> Clip {
        match self.ramp_property(v0, v1) {
            Some((retime, source_out)) => Clip::from(ClipData {
                retime: Some(retime),
                source_out,
                ..(**self).clone()
            }),

            None => self.clone(),
        }
    }

    pub fn identity_end(&self) -> Rational {
        self.source_in
            .checked_add(self.place_duration)
            .unwrap_or(self.source_in)
    }

    pub fn effective_retime(&self) -> Property {
        if let Some(map) = &self.retime {
            return map.clone();
        }
        let end = self.identity_end();
        Property {
            animation: Animation::Keyframed(vec![
                Keyframe {
                    time: Rational::ZERO,
                    value: self.source_in.to_f64(),
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                },
                Keyframe {
                    time: self.place_duration,
                    value: end.to_f64(),
                    interp_in: SideInterp::Linear,
                    interp_out: SideInterp::Linear,
                },
            ]),
            extra: serde_json::Map::new(),
        }
    }

    pub fn follow_timing(&mut self, before: &Clip, after: &Clip) -> Option<()> {
        let head = after.place_start.checked_sub(before.place_start).ok()?;
        let tail = after.place_end().checked_sub(before.place_end()).ok()?;
        let own = self.place_start.checked_add(head).ok()?;
        let end = self.place_end().checked_add(tail).ok()?;
        if own.is_negative() || own >= end {
            return None;
        }
        let same_take = self.source_in == before.source_in
            && self.source_out == before.source_out
            && self.place_duration == before.place_duration
            && self.retime == before.retime;
        let mut next = after.clone();
        if !same_take {
            let at = self.place_start.max(before.place_start);
            if at >= self.place_end().min(before.place_end()) {
                return None;
            }
            let shift = self
                .source_at(at)?
                .checked_sub(before.source_at(at)?)
                .ok()?;
            if own < next.place_start {
                next = next.extend_start(own)?;
            }
            if end > next.place_end() {
                next = next.extend_end(end)?;
            }
            if own > next.place_start {
                next = next.trim_start(own)?;
            }
            if end < next.place_end() {
                next = next.trim_end(end)?;
            }
            if !shift.is_zero() {
                next = next.slip(shift)?;
            }
        }
        self.place_start = own;
        self.place_duration = end.checked_sub(own).ok()?;
        self.source_in = next.source_in;
        self.source_out = next.source_out;
        self.retime.clone_from(&next.retime);
        Some(())
    }

    pub fn stretched(&self, start: Rational, end: Rational) -> Option<Clip> {
        let length = end.checked_sub(start).ok()?;
        if length <= Rational::ZERO || self.place_duration <= Rational::ZERO {
            return None;
        }
        let k = length.checked_div(self.place_duration).ok()?;
        let mut map = self.effective_retime();
        let animation = map.animation.stretched(Rational::ZERO, k)?;
        crate::reactions::retime::clip::stretch(&mut map, self.place_duration, k);
        Some(Clip::from(ClipData {
            place_start: start,
            place_duration: length,
            retime: Some(Property {
                animation,
                extra: map.extra,
            }),
            ..(**self).clone()
        }))
    }

    pub fn constant_speed(&self) -> Option<f64> {
        let Some(speeds) = self.span_speeds(true) else {
            return self.retime.is_none().then_some(1.0);
        };
        let first = *speeds.first()?;
        speeds
            .iter()
            .all(|v| (v - first).abs() < 1e-6)
            .then_some(first)
    }

    fn span_speeds(&self, visible: bool) -> Option<Vec<f64>> {
        let Animation::Keyframed(keys) = &self.retime.as_ref()?.animation else {
            return None;
        };
        if keys.len() < 2 {
            return None;
        }
        let keys = &*crate::anim::dynamic::baked(keys);

        let side = |s: SideInterp, chord: f64| match s {
            SideInterp::Bezier { speed, .. } => speed,
            SideInterp::Hold => 0.0,
            SideInterp::Linear | SideInterp::Auto { .. } | SideInterp::Dynamic(_) => chord,
        };
        let mut out = Vec::with_capacity((keys.len() - 1) * 2);
        if visible
            && (keys.first()?.time > Rational::ZERO || keys.last()?.time < self.place_duration)
        {
            out.push(0.0);
        }
        for i in 0..keys.len() - 1 {
            if visible
                && (keys[i + 1].time <= Rational::ZERO || keys[i].time >= self.place_duration)
            {
                continue;
            }
            let dt = keys[i + 1].time.checked_sub(keys[i].time).ok()?.to_f64();
            if dt <= 0.0 {
                return None;
            }
            let chord = (keys[i + 1].value - keys[i].value) / dt;
            if visible {
                out.push(chord);
            }
            out.push(side(crate::anim::resolved_side(keys, i, true), chord));
            out.push(side(crate::anim::resolved_side(keys, i + 1, false), chord));
        }
        Some(out)
    }

    pub(crate) fn speed_ends(&self) -> Option<[SpeedEnd; 2]> {
        let Animation::Keyframed(keys) = &self.retime.as_ref()?.animation else {
            return None;
        };
        let speeds = self.end_speeds().unwrap_or_default();
        let end = |key: &Keyframe, speed: f64| SpeedEnd {
            time: key.time.to_f64(),
            source: key.value,
            speed: if speed == 0.0 { 1.0 } else { speed },
        };
        Some([end(keys.first()?, speeds.0), end(keys.last()?, speeds.1)])
    }

    pub fn keep_held(&mut self, was: &Clip) {
        if let Ok(from) = self.place_start.checked_sub(was.place_start) {
            crate::stabilise::span::keep_held(was, self, from, Rational::ONE);
        }
    }

    pub fn end_speeds(&self) -> Option<(f64, f64)> {
        let speeds = self.span_speeds(false)?;
        Some((*speeds.first()?, *speeds.last()?))
    }

    pub fn ramp_view(&self) -> Option<(f64, f64)> {
        let Animation::Keyframed(keys) = &self.retime.as_ref()?.animation else {
            return None;
        };
        if keys.len() != 2 {
            return None;
        }
        self.end_speeds()
    }

    pub fn source_reach(&self, span: placement::SourceSpan) -> Option<(Rational, Rational)> {
        if self.retime.is_some() {
            return None;
        }
        let start = self.place_start.checked_sub(self.source_in).ok()?;
        let end = start.checked_add(span.duration()?).ok()?;
        Some((start, end))
    }

    pub fn contains(&self, lt: f64) -> bool {
        lt >= self.place_start.to_f64() && lt < self.place_end().to_f64()
    }

    pub fn source_time(&self, lt: f64) -> f64 {
        let clip_time = crate::time::layer_time(lt, self.place_start);
        crate::time::on_grid(match &self.retime {
            Some(map) => placement::mapped_time(map, clip_time),
            None => self.source_in.to_f64() + clip_time,
        })
    }

    pub fn trim_window(&self) -> Option<(Rational, Rational)> {
        if self.retime.as_ref().is_some_and(|p| {
            placement::uses_source_clock(p)
                || matches!(p.animation, Animation::Keyframed(_) | Animation::Layered(_))
        }) {
            return None;
        }
        let (a, b) = (self.source_in, self.source_out);
        Some((a.min(b), a.max(b)))
    }

    pub fn held_source_time(&self, lt: f64) -> f64 {
        let t = self.source_time(lt);
        self.trim_window()
            .map_or(t, |(a, b)| t.max(a.to_f64()).min(b.to_f64()))
    }

    pub fn nested_time(&self, nested: &Composition, lt: f64) -> f64 {
        nested::source_time(self, nested, lt)
    }

    pub fn source_at(&self, at: Rational) -> Option<Rational> {
        let tau = at.checked_sub(self.place_start).ok()?;
        let shown = match &self.retime {
            None => self.source_in.checked_add(tau).ok()?,
            Some(map) => {
                let time = Rational::from_f64_on_grid(
                    placement::mapped_time(map, tau.to_f64()),
                    Rational::FLICK_DEN,
                )
                .ok()?;
                if placement::uses_source_clock(map) {
                    return Some(time);
                }
                time
            }
        };
        Some(
            self.trim_window()
                .map_or(shown, |(a, b)| shown.max(a).min(b)),
        )
    }

    pub(super) fn spare(
        &self,
        at_start: bool,
        source_duration: Option<Rational>,
    ) -> Option<Rational> {
        let speed = self
            .end_speeds()
            .map_or(1.0, |(v0, v1)| if at_start { v0 } else { v1 });
        if speed == 0.0 {
            return None;
        }

        let edge = if at_start {
            self.source_in
        } else {
            self.source_out
        };
        let left = if at_start == (speed > 0.0) {
            edge
        } else {
            source_duration?.checked_sub(edge).ok()?
        }
        .max(Rational::ZERO);
        if speed.abs() == 1.0 {
            return Some(left);
        }
        Rational::from_f64_on_grid(left.to_f64() / speed.abs(), Rational::FLICK_DEN).ok()
    }

    fn audio_part(&self, link: Uuid) -> Clip {
        let mut sound = self.clone();
        sound
            .effects
            .retain(|fx| crate::fx::builtins::is_audio_effect(&fx.effect.match_name));
        sound.inputs = None;
        sound.placement = None;
        sound.masks.clear();
        sound.paint.clear();
        sound.puppet = None;
        sound.graph = None;
        sound.grade_versions = None;
        sound.transition = None;
        sound.edges = Default::default();
        sound.blend = None;
        sound.link = Some(link);
        sound.audible = true;
        sound
    }

    pub(super) fn sound_copy(&self, link: Uuid) -> Clip {
        let mut sound = self.audio_part(link);
        sound.linked_by_user = false;
        sound.renew();
        sound
    }

    pub fn detach_audio(&mut self) -> Clip {
        let link = self.link.unwrap_or_else(Uuid::now_v7);
        let mut sound = self.audio_part(link);
        sound.id = Uuid::now_v7();
        self.link = Some(link);
        self.audible = false;
        self.effects
            .retain(|fx| !crate::fx::builtins::is_audio_effect(&fx.effect.match_name));
        sound
    }

    pub fn duplicate(&self) -> Clip {
        let mut copy = self.clone();
        copy.renew();
        copy.group = None;
        copy
    }

    pub fn renew(&mut self) {
        crate::edits::identity::renew_clip(self);
    }

    pub fn shift_keys(&mut self, delta: Rational) {
        self.gain_db = super::clip_gain::shifted(&self.gain_db, delta);
        self.shift_geometry(delta);
        crate::preset::shift_keys(&mut self.effects, delta);
        if let Some(graph) = &mut self.graph {
            crate::preset::shift_keys(&mut graph.nodes, delta);
        }
        if let Some(inputs) = &mut self.inputs {
            crate::preset::shift_keys(std::slice::from_mut(inputs), delta);
        }
        for version in self.grade_versions.iter_mut().flat_map(|s| &mut s.versions) {
            crate::preset::shift_keys(&mut version.effects, delta);
        }
    }

    fn map_split(&self, tau: Rational) -> Option<(Option<Property>, Option<Property>, Rational)> {
        let Some(map) = self.retime.as_ref() else {
            return Some((None, None, self.source_in.checked_add(tau).ok()?));
        };
        if placement::uses_source_clock(map) {
            let right = placement::rebase_map(map, tau)?;
            return Some((
                Some(map.clone()),
                Some(right),
                placement::source_on_grid(map, tau).ok()?,
            ));
        }
        if matches!(map.animation, Animation::Expression(_)) {
            return None;
        }
        let on_grid = |v: f64| Rational::from_f64_on_grid(v, Rational::FLICK_DEN).ok();

        let mut whole = map.clone();
        whole.cut_preserving_shape(tau);
        let Animation::Keyframed(keys) = &whole.animation else {
            let s = on_grid(map.value_at(tau.to_f64()))?;
            return Some((Some(map.clone()), Some(map.clone()), s));
        };
        let s_cut = on_grid(whole.value_at(tau.to_f64()))?;

        let keyed = |keys: Vec<Keyframe>| {
            Some(Property {
                animation: Animation::Keyframed(keys),
                extra: map.extra.clone(),
            })
        };
        let left = keyed(keys.iter().filter(|k| k.time <= tau).copied().collect())?;
        let mut rebased = Vec::new();
        for k in keys.iter().filter(|k| k.time >= tau) {
            rebased.push(Keyframe {
                time: k.time.checked_sub(tau).ok()?,
                ..*k
            });
        }
        let right = keyed(rebased)?;
        Some((Some(left), Some(right), s_cut))
    }

    pub fn cut(&self, at: Rational) -> Option<(Clip, Clip)> {
        let (mut left, mut right) = self.halves(at)?;
        crate::edits::identity::renew_clip_contents(&mut left);
        right.renew();
        Some((left, right))
    }

    pub(super) fn halves(&self, at: Rational) -> Option<(Clip, Clip)> {
        let tau_clip = at.checked_sub(self.place_start).ok()?;
        if tau_clip <= Rational::ZERO || tau_clip >= self.place_duration {
            return None;
        }
        let (left_retime, right_retime, s_cut) = self.map_split(tau_clip)?;
        let right_duration = self.place_duration.checked_sub(tau_clip).ok()?;
        let mut left = self.clone();
        left.source_out = s_cut;
        left.place_duration = tau_clip;
        left.retime = left_retime;
        left.fade_out = Fade::default();
        left.edges[1] = None;
        let mut right = self.clone();
        right.source_in = s_cut;
        right.place_start = at;
        right.place_duration = right_duration;
        right.retime = right_retime;
        right.fade_in = Fade::default();
        right.transition = None;
        right.edges[0] = None;
        right.shift_keys(Rational::ZERO.checked_sub(tau_clip).ok()?);
        left.keep_held(self);
        right.keep_held(self);
        Some((left, right))
    }

    pub fn slide(&self, delta: Rational) -> Option<Clip> {
        let place_start = self.place_start.checked_add(delta).ok()?;
        if place_start.is_negative() {
            return None;
        }
        Some(Clip::from(ClipData {
            place_start,
            ..(**self).clone()
        }))
    }

    pub fn slip(&self, delta: Rational) -> Option<Clip> {
        self.slip_with_span(delta, placement::SourceSpan::Unknown)
    }

    pub fn slip_with_span(&self, delta: Rational, span: placement::SourceSpan) -> Option<Clip> {
        let source_in = self.source_in.checked_add(delta).ok()?;
        if span != placement::SourceSpan::Open && source_in.is_negative() {
            return None;
        }
        let source_out = self.source_out.checked_add(delta).ok()?;
        let by = delta.to_f64();
        let retime = match &self.retime {
            None => None,
            Some(map) => Some(Property {
                animation: match &map.animation {
                    Animation::Static(v) => Animation::Static(v + by),
                    Animation::Keyframed(keys) => Animation::Keyframed(
                        keys.iter()
                            .map(|k| Keyframe {
                                value: k.value + by,
                                ..*k
                            })
                            .collect(),
                    ),
                    Animation::Expression(_) | Animation::Layered(_) => return None,
                },
                extra: map.extra.clone(),
            }),
        };
        Some(Clip::from(ClipData {
            source_in,
            source_out,
            retime,
            ..(**self).clone()
        }))
    }

    pub fn trim_end(&self, new_end: Rational) -> Option<Clip> {
        let tau = new_end.checked_sub(self.place_start).ok()?;
        if tau <= Rational::ZERO || tau >= self.place_duration {
            return None;
        }
        let (left, _, source_out) = self.map_split(tau)?;
        let mut trimmed = Clip::from(ClipData {
            source_out,
            place_duration: tau,
            retime: left,
            ..(**self).clone()
        });
        trimmed.keep_held(self);
        Some(trimmed)
    }

    pub fn trim_start(&self, new_start: Rational) -> Option<Clip> {
        let tau = new_start.checked_sub(self.place_start).ok()?;
        if tau <= Rational::ZERO || tau >= self.place_duration {
            return None;
        }
        let (_, right, source_in) = self.map_split(tau)?;
        let place_duration = self.place_duration.checked_sub(tau).ok()?;
        let mut trimmed = Clip::from(ClipData {
            source_in,
            place_start: new_start,
            place_duration,
            retime: right,
            ..(**self).clone()
        });
        trimmed.shift_keys(Rational::ZERO.checked_sub(tau).ok()?);
        trimmed.keep_held(self);
        Some(trimmed)
    }

    pub fn extend_end(&self, new_end: Rational) -> Option<Clip> {
        let duration = new_end.checked_sub(self.place_start).ok()?;
        if duration <= self.place_duration {
            return None;
        }
        let mut extended = self.extended(duration.checked_sub(self.place_duration).ok()?, false)?;
        extended.keep_held(self);
        Some(extended)
    }

    pub fn extend_start(&self, new_start: Rational) -> Option<Clip> {
        if new_start >= self.place_start || new_start.is_negative() {
            return None;
        }
        let by = self.place_start.checked_sub(new_start).ok()?;
        let mut extended = self.extended(by, true)?;
        extended.shift_keys(by);
        extended.keep_held(self);
        Some(extended)
    }

    fn extended(&self, added: Rational, at_start: bool) -> Option<Clip> {
        let duration = self.place_duration.checked_add(added).ok()?;
        if let Some(map) = self
            .retime
            .as_ref()
            .filter(|m| placement::uses_source_clock(m))
        {
            let by = if at_start {
                Rational::ZERO.checked_sub(added).ok()?
            } else {
                Rational::ZERO
            };
            return placement::extend_mapped(self, map, duration, by);
        }
        let speed = self
            .end_speeds()
            .map_or(1.0, |(v0, v1)| if at_start { v0 } else { v1 });
        let consumed =
            Rational::from_f64_on_grid(speed * added.to_f64(), Rational::FLICK_DEN).ok()?;

        let flat = |time: Rational, value: f64| Keyframe {
            time,
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let retime = match &self.retime {
            None => None,
            Some(map) => {
                let Animation::Keyframed(keys) = &map.animation else {
                    return None;
                };
                let grown = if at_start {
                    let first = keys.first()?;
                    let mut grown =
                        vec![flat(Rational::ZERO, first.value - speed * added.to_f64())];
                    for k in keys {
                        grown.push(Keyframe {
                            time: k.time.checked_add(added).ok()?,
                            ..*k
                        });
                    }
                    grown
                } else {
                    let last = keys.last()?;
                    let mut grown = keys.clone();
                    grown.push(flat(duration, last.value + speed * added.to_f64()));
                    grown
                };
                Some(Property {
                    animation: Animation::Keyframed(grown),
                    extra: map.extra.clone(),
                })
            }
        };
        Some(if at_start {
            Clip::from(ClipData {
                place_start: self.place_start.checked_sub(added).ok()?,
                place_duration: duration,
                source_in: self.source_in.checked_sub(consumed).ok()?,
                retime,
                ..(**self).clone()
            })
        } else {
            Clip::from(ClipData {
                place_duration: duration,
                source_out: self.source_out.checked_add(consumed).ok()?,
                retime,
                ..(**self).clone()
            })
        })
    }
}
