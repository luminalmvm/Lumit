use super::*;

impl BridgeSideInterp {
    #[frb(ignore)]
    pub(crate) fn read(side: SideInterp) -> BridgeSideInterp {
        match side {
            SideInterp::Hold => BridgeSideInterp::Hold,
            SideInterp::Linear => BridgeSideInterp::Linear,
            SideInterp::Bezier { speed, influence } => {
                BridgeSideInterp::Bezier(BridgeBezierSide { speed, influence })
            }
            SideInterp::Auto {
                clamped,
                speed,
                influence,
            } => BridgeSideInterp::Auto(BridgeAutoSide {
                clamped,
                speed,
                influence,
            }),
            SideInterp::Dynamic(ease) => {
                BridgeSideInterp::Dynamic(dynamic_side::BridgeDynamicSide::read(ease))
            }
        }
    }

    #[frb(ignore)]
    pub(crate) fn write(self) -> SideInterp {
        match self {
            BridgeSideInterp::Hold => SideInterp::Hold,
            BridgeSideInterp::Linear => SideInterp::Linear,
            BridgeSideInterp::Bezier(side) => SideInterp::Bezier {
                speed: side.speed,
                influence: side.influence,
            },
            BridgeSideInterp::Auto(side) => SideInterp::Auto {
                clamped: side.clamped,
                speed: side.speed,
                influence: side.influence,
            },
            BridgeSideInterp::Dynamic(side) => SideInterp::Dynamic(side.write()),
        }
    }
}

impl BridgeKeyframe {
    /// One key, its time carried into **comp** time by `offset` — the layer's
    /// `start_offset`, where its own zero sits on the composition's clock.
    /// The engine keys every property in layer-local seconds so a
    /// layer's animation travels with it; the interface draws and edits in comp
    /// frames. This is the one place the two are reconciled.
    #[frb(ignore)]
    pub(super) fn read_at(key: &Keyframe, offset: Rational) -> BridgeKeyframe {
        let time = key.time.checked_add(offset).unwrap_or(key.time);
        BridgeKeyframe {
            time: BridgeRational {
                num: time.num(),
                den: time.den(),
            },
            value: key.value,
            interp_in: BridgeSideInterp::read(key.interp_in),
            interp_out: BridgeSideInterp::read(key.interp_out),
        }
    }

    /// The way back: a comp-time key returned to the layer's own clock.
    #[frb(ignore)]
    pub(super) fn write_at(&self, offset: Rational) -> Result<Keyframe, BridgeError> {
        let key = Keyframe {
            time: Rational::new(self.time.num, self.time.den)
                .map_err(|_| BridgeError::InvalidKeyframes)?,
            value: self.value,
            interp_in: self.interp_in.write(),
            interp_out: self.interp_out.write(),
        };
        lumit_core::edits::key_on_layer_clock(key, offset).ok_or(BridgeError::InvalidKeyframes)
    }
}

impl BridgeExpressionLanguage {
    #[frb(ignore)]
    pub(crate) fn of(language: lumit_core::expression::script::Language) -> Self {
        match language {
            lumit_core::expression::script::Language::Rhai => Self::Rhai,
            lumit_core::expression::script::Language::JavaScript => Self::JavaScript,
        }
    }

    #[frb(ignore)]
    pub(crate) fn read(self) -> lumit_core::expression::script::Language {
        match self {
            Self::Rhai => lumit_core::expression::script::Language::Rhai,
            Self::JavaScript => lumit_core::expression::script::Language::JavaScript,
        }
    }
}

impl BridgeScalar {
    /// This channel with its keys on the composition's clock — see
    /// [`BridgeKeyframe::read_at`] for why the seam converts. Pass the
    /// layer's `start_offset`; the offset is never guessed, so a caller that
    /// has no layer cannot forget one.
    #[frb(ignore)]
    pub(crate) fn read_at(property: &Property, offset: Rational) -> BridgeScalar {
        Self::read_curve(&property.animation, property, offset)
    }

    #[frb(ignore)]
    pub(super) fn read_curve(animation: &Animation, property: &Property, offset: Rational) -> Self {
        match animation {
            Animation::Layered(stack) => BridgeScalar::Layered(
                Box::new(Self::read_curve(&stack.base, property, offset)),
                stack
                    .lanes
                    .iter()
                    .map(|lane| BridgeAnimationLane::read(lane, offset))
                    .collect(),
            ),
            Animation::Static(value) => BridgeScalar::Static(*value),
            // A keyframed property with no keys is not a curve anything can
            // evaluate, and the editing ops never produce one (removing the last
            // key collapses to static). It reads as the value the engine itself
            // would evaluate it to, so it normalises on write-back rather than
            // being an unwritable value.
            Animation::Keyframed(keys) if keys.is_empty() => {
                BridgeScalar::Static(property.value_at(0.0))
            }
            Animation::Keyframed(keys) => BridgeScalar::Keyframed(
                keys.iter()
                    .map(|k| BridgeKeyframe::read_at(k, offset))
                    .collect(),
            ),
            Animation::Expression(expr) => BridgeScalar::Expression(
                expr.clone(),
                BridgeExpressionLanguage::of(property.expression_language()),
                property.keys_under_expression().map(|keys| {
                    keys.iter()
                        .map(|k| BridgeKeyframe::read_at(k, offset))
                        .collect()
                }),
            ),
        }
    }

    /// This channel as an [`Animation`], or a calm error when the keys are not a
    /// curve the engine can evaluate.
    ///
    /// Deliberately separate from assigning it: a point or a colour has to
    /// validate every channel *before* writing any of them, or a bad third
    /// channel would leave the parameter half-updated.
    #[frb(ignore)]
    pub(crate) fn animation_at(&self, offset: Rational) -> Result<Animation, BridgeError> {
        match self {
            BridgeScalar::Layered(base, lanes) => Self::stack_at(base, lanes, offset),
            BridgeScalar::Static(value) if !value.is_finite() => Err(BridgeError::InvalidKeyframes),
            BridgeScalar::Static(value) => Ok(Animation::Static(*value)),
            BridgeScalar::Keyframed(keys) => {
                let keys = keys
                    .iter()
                    .map(|key| key.write_at(offset))
                    .collect::<Result<Vec<_>, _>>()?;
                lumit_core::edits::keyframed(keys).ok_or(BridgeError::InvalidKeyframes)
            }
            BridgeScalar::Expression(expr, ..) => Ok(Animation::Expression(expr.clone())),
        }
    }

    /// The keys this expression carries, on the layer's clock, when it carries
    /// a list and the list is a curve the engine can evaluate (an empty list
    /// is no keys). `None` for anything else, which leaves a property's keys.
    #[frb(ignore)]
    pub(crate) fn keys_under_at(&self, offset: Rational) -> Option<Vec<Keyframe>> {
        let BridgeScalar::Expression(_, _, Some(keys)) = self.base_scalar() else {
            return None;
        };
        let keys: Vec<Keyframe> = keys
            .iter()
            .map(|k| k.write_at(offset))
            .collect::<Result<_, _>>()
            .ok()?;
        if keys.is_empty() {
            return Some(keys);
        }
        match lumit_core::edits::keyframed(keys) {
            Some(Animation::Keyframed(keys)) => Some(keys),
            _ => None,
        }
    }

    /// Put `animation` on `property`: this channel's own, already checked by
    /// [`Self::animation_at`] and held to whatever bounds apply.
    ///
    /// The one way a channel reaches a property that can hold an expression,
    /// because an expression is two things: its text, which is the animation,
    /// and its language, which is written beside it. A caller that assigned
    /// the animation alone would hand a JavaScript expression to Rhai.
    ///
    /// The keys an expression carries go under it when it was already an
    /// expression: a new one keeps the keys the property had, which
    /// [`Property::set_animation`] puts there itself. Keys that are not a curve
    /// the engine can evaluate are left as they were.
    #[frb(ignore)]
    pub(crate) fn put(&self, property: &mut Property, animation: Animation, offset: Rational) {
        let was_expression = matches!(property.animation.base(), Animation::Expression(_));
        let animation = self.over(&property.animation, animation, offset);
        property.set_animation(animation);
        if let BridgeScalar::Expression(_, language, _) = self.base_scalar() {
            property.set_expression_language(language.read());
            if let (true, Some(keys)) = (was_expression, self.keys_under_at(offset)) {
                property.set_keys_under_expression(&keys);
            }
        }
    }
}

impl BridgeEffectValue {
    /// `offset` is the owning layer's `start_offset`, carrying every key onto
    /// the composition's clock.
    #[frb(ignore)]
    pub(super) fn read_at(param: &EffectParam, offset: Rational) -> BridgeEffectValue {
        match &param.value {
            EffectValue::Float(property) => {
                BridgeEffectValue::Float(BridgeScalar::read_at(property, offset))
            }
            EffectValue::Point(x, y) => BridgeEffectValue::Point(BridgePoint {
                x: BridgeScalar::read_at(x, offset),
                y: BridgeScalar::read_at(y, offset),
            }),
            EffectValue::Colour(channels) => BridgeEffectValue::Colour(BridgeColour {
                r: BridgeScalar::read_at(&channels[0], offset),
                g: BridgeScalar::read_at(&channels[1], offset),
                b: BridgeScalar::read_at(&channels[2], offset),
                a: BridgeScalar::read_at(&channels[3], offset),
            }),
            EffectValue::Bool(value) => BridgeEffectValue::Bool(*value),
            EffectValue::Choice(index) => BridgeEffectValue::Choice(*index),
            EffectValue::Seed(seed) => effect_seed::read(param, *seed, offset),
            EffectValue::File(file) => BridgeEffectValue::File(BridgeFileParam {
                paths: file.paths.clone(),
                index: BridgeScalar::read_at(&file.index, offset),
            }),
            EffectValue::Layer(layer) => BridgeEffectValue::Layer(*layer),
            EffectValue::Clip(clip) => BridgeEffectValue::Clip(*clip),
            EffectValue::MaskPath(mask) => BridgeEffectValue::MaskPath(*mask),
            EffectValue::Curve(points) => {
                BridgeEffectValue::Curve(points.iter().map(|xy| xy.to_vec()).collect())
            }
            EffectValue::Shape(points) => {
                BridgeEffectValue::Shape(points.iter().map(|xy| xy.to_vec()).collect())
            }
            EffectValue::Text(name) => BridgeEffectValue::Text(name.clone()),
            EffectValue::Gradient(ramp) => BridgeEffectValue::Gradient {
                start: ramp.start,
                end: ramp.end,
                midpoints: ramp.midpoints.to_vec(),
                stops: ramp
                    .stops
                    .iter()
                    .map(|s| crate::api::shape::BridgeGradientStop {
                        position: BridgeScalar::read_at(&s.position, offset),
                        colour: crate::shape_paint::read(&s.colour, offset),
                        opacity: BridgeScalar::read_at(&s.opacity, offset),
                        midpoint: s.midpoint,
                    })
                    .collect(),
            },
        }
    }

    /// Overwrite `target` with this value, held inside `bounds`.
    ///
    /// A parameter's *kind* is declared by the effect's schema and is not the
    /// panel's to change, so a mismatched pair is refused rather than replacing
    /// the value: writing a number to a colour would leave an instance the
    /// effect's own resolver cannot read, and it would be undoable but not
    /// obviously wrong on screen.
    ///
    /// `bounds` is the parameter's declared hard range ([`hard_bounds`]), and it
    /// is applied here rather than trusted to the caller — see [`clamp_animation`].
    #[frb(ignore)]
    pub(super) fn write_at(
        self,
        param: &mut EffectParam,
        offset: Rational,
        bounds: (Option<f64>, Option<f64>),
    ) -> Result<(), BridgeError> {
        match (self, &mut param.value) {
            (BridgeEffectValue::Float(scalar), EffectValue::Float(property)) => {
                let animation = clamp_animation(scalar.animation_at(offset)?, bounds);
                scalar.put(property, animation, offset);
                Ok(())
            }
            (BridgeEffectValue::Point(point), EffectValue::Point(x, y)) => {
                let (ax, ay) = (point.x.animation_at(offset)?, point.y.animation_at(offset)?);
                point.x.put(x, clamp_animation(ax, bounds), offset);
                point.y.put(y, clamp_animation(ay, bounds), offset);
                Ok(())
            }
            (BridgeEffectValue::Colour(colour), EffectValue::Colour(channels)) => {
                let animations = [
                    colour.r.animation_at(offset)?,
                    colour.g.animation_at(offset)?,
                    colour.b.animation_at(offset)?,
                    colour.a.animation_at(offset)?,
                ];
                let scalars = [&colour.r, &colour.g, &colour.b, &colour.a];
                for ((property, animation), scalar) in
                    channels.iter_mut().zip(animations).zip(scalars)
                {
                    scalar.put(property, clamp_animation(animation, bounds), offset);
                }
                Ok(())
            }
            (BridgeEffectValue::Bool(value), EffectValue::Bool(target)) => {
                *target = value;
                Ok(())
            }
            (BridgeEffectValue::Choice(index), EffectValue::Choice(target)) => {
                *target = index;
                Ok(())
            }
            (BridgeEffectValue::Seed(seed), _) => effect_seed::write(param, seed, offset),
            (BridgeEffectValue::File(file), EffectValue::File(target)) => {
                let animation = file.index.animation_at(offset)?;
                *target = FileParam {
                    paths: file.paths,
                    index: Property {
                        animation,
                        // The index's own forward-compatibility fields survive a
                        // path change, as they do for every other property here.
                        extra: std::mem::take(&mut target.index.extra),
                    },
                    extra: std::mem::take(&mut target.extra),
                };
                Ok(())
            }
            (BridgeEffectValue::Layer(layer), EffectValue::Layer(target)) => {
                *target = layer;
                Ok(())
            }
            (BridgeEffectValue::Clip(clip), EffectValue::Clip(target)) => {
                *target = clip;
                Ok(())
            }
            (BridgeEffectValue::MaskPath(mask), EffectValue::MaskPath(target)) => {
                *target = mask;
                Ok(())
            }
            (BridgeEffectValue::Curve(points), EffectValue::Curve(target)) => {
                // A pair that is not a pair is dropped rather than refused:
                // the value is straightened on read anyway, and a row short
                // of a coordinate is a malformed message, not a kind
                // mismatch.
                *target = points
                    .iter()
                    .filter(|xy| xy.len() >= 2)
                    .map(|xy| [xy[0], xy[1]])
                    .collect();
                Ok(())
            }
            (BridgeEffectValue::Text(name), EffectValue::Text(target)) => {
                *target = name;
                Ok(())
            }
            // As a curve's: a pair short of a coordinate is dropped.
            (BridgeEffectValue::Shape(points), EffectValue::Shape(target)) => {
                *target = points
                    .iter()
                    .filter(|xy| xy.len() >= 2)
                    .map(|xy| [xy[0], xy[1]])
                    .collect();
                Ok(())
            }
            // As a shape gradient's stops, held to its cap and its ranges.
            (
                BridgeEffectValue::Gradient {
                    start,
                    end,
                    midpoints,
                    stops,
                },
                EffectValue::Gradient(target),
            ) => {
                use crate::api::layer::clamped_property;
                let written = stops
                    .iter()
                    .take(lumit_core::shape::MAX_GRADIENT_STOPS)
                    .map(|s| {
                        Ok(lumit_core::shape::GradientStop {
                            position: clamped_property(&s.position, offset, 0.0, 100.0)?,
                            colour: crate::shape_paint::write(&s.colour, offset)?,
                            opacity: clamped_property(&s.opacity, offset, 0.0, 100.0)?,
                            midpoint: lumit_core::shape::gradient::held_middle(s.midpoint),
                        })
                    })
                    .collect::<Result<_, BridgeError>>()?;
                let held = |at: f64, rest: f64| {
                    if at.is_finite() {
                        at.clamp(0.0, 100.0)
                    } else {
                        rest
                    }
                };
                *target = lumit_core::fx::colour_stops::ColourRamp {
                    start: held(start, 0.0),
                    end: held(end, 100.0),
                    midpoints: crate::shape_item::write_middles(&midpoints),
                    stops: crate::expr_notes::keep(&target.stops, written),
                };
                Ok(())
            }
            _ => Err(BridgeError::ParamKindMismatch),
        }
    }
}

/// The two numbers a parameter's stored value may never leave, or `None` either
/// side where it is unbounded there (docs/08 §1.2).
///
/// **A slider's travel is not a bound.** Typing past it is allowed, and that is
/// the whole difference between a soft range and a hard one — so only the `hard`
/// pair, a closed [`ParamKind::Slider`]'s range (which is both its travel and
/// its bound) and a colour's per-channel range answer here. Every other
/// kind is unbounded by declaration, an `Angle` deliberately so: it winds
/// through full turns rather than stopping at 360.
///
/// [`ParamKind::Slider`]: lumit_core::fx::schema::ParamKind::Slider
#[frb(ignore)]
pub(super) fn hard_bounds(kind: &lumit_core::fx::schema::ParamKind) -> (Option<f64>, Option<f64>) {
    use lumit_core::fx::schema::ParamKind;
    match *kind {
        ParamKind::Float { hard, .. } => hard,
        ParamKind::Int { hard, .. } => (hard.0.map(|v| v as f64), hard.1.map(|v| v as f64)),
        // A closed range and a colour's channel range are hard by definition.
        ParamKind::Slider { range, .. } | ParamKind::Colour { range, .. } => {
            (Some(range.0), Some(range.1))
        }
        _ => (None, None),
    }
}

/// `animation` with every value it can take pulled inside `bounds`.
///
/// **Clamping an animation means clamping its keys**, not only the number the
/// playhead happens to be over — the same rule the mask scalars' own
/// `clamped_property` follows. A radius keyed to −40 three seconds away is just
/// as far out of range as one set to −40 now, and it would arrive the moment the
/// playhead did.
///
/// An expression cannot be clamped here at all: it is a string until it runs, so
/// it passes through and the resolve step's own reads keep their clamps. A pair
/// that is not a range — either end NaN, or a low above its high — is left alone
/// rather than trusted, because `f64::clamp` panics on both and an engine crate
/// does not panic (docs/14 §4).
#[frb(ignore)]
fn clamp_animation(animation: Animation, bounds: (Option<f64>, Option<f64>)) -> Animation {
    let lo = bounds.0.unwrap_or(f64::NEG_INFINITY);
    let hi = bounds.1.unwrap_or(f64::INFINITY);
    if !(lo <= hi) || (lo.is_infinite() && hi.is_infinite()) {
        return animation;
    }
    match animation {
        Animation::Layered(mut stack) => {
            stack.base = clamp_animation(stack.base, bounds);
            Animation::Layered(stack)
        }
        Animation::Static(value) => Animation::Static(value.clamp(lo, hi)),
        Animation::Keyframed(keys) => Animation::Keyframed(
            keys.into_iter()
                .map(|key| Keyframe {
                    value: key.value.clamp(lo, hi),
                    ..key
                })
                .collect(),
        ),
        expression => expression,
    }
}

impl BridgeScalar {
    pub(crate) fn property(
        &self,
        animation: Animation,
        offset: Rational,
    ) -> Result<Property, BridgeError> {
        use lumit_core::{anim::KEYS_UNDER_EXPRESSION, expression::script::SLOT_KEY};
        let mut property = Property::fixed(0.0);
        self.put(&mut property, animation, offset);
        if let Some(keys) = self.keys_under_at(offset) {
            let keys = serde_json::to_value(keys).map_err(|_| BridgeError::InvalidKeyframes)?;
            if let Some(note) = property
                .extra
                .get_mut(SLOT_KEY)
                .and_then(serde_json::Value::as_object_mut)
            {
                note.insert(KEYS_UNDER_EXPRESSION.into(), keys);
            }
        }
        Ok(property)
    }
    pub(crate) fn property_at(&self, offset: Rational) -> Result<Property, BridgeError> {
        self.property(self.animation_at(offset)?, offset)
    }
    pub(crate) fn written_on(
        &self,
        held: &Property,
        offset: Rational,
    ) -> Result<Property, BridgeError> {
        let mut next = held.clone();
        self.put(&mut next, self.animation_at(offset)?, offset);
        Ok(next)
    }
}
