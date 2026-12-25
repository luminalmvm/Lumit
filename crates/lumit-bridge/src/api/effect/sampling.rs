use super::*;

#[frb(ignore)]
pub(super) fn sample_scalars_and_turns(
    scalars: Vec<BridgeScalar>,
    turns: Vec<BridgeScalar>,
    time: BridgeRational,
) -> Vec<f64> {
    let seconds = seconds_of(time);
    let mut out: Vec<f64> = scalars
        .into_iter()
        .map(|scalar| sample_at(scalar, seconds))
        .collect();
    for turn in turns.chunks_exact(3) {
        let mut group = lumit_core::model::TransformGroup::default();
        for (to, from) in group.orientation.iter_mut().zip(turn) {
            to.animation = from
                .animation_at(Rational::ZERO)
                .unwrap_or(Animation::Static(0.0));
        }
        let (x, y, z) = group.orientation_at(seconds, &|p| p.value_at(seconds));
        out.extend([x, y, z]);
    }
    out
}

/// A bridge time in seconds, and zero for the denominator no rational has.
pub(super) fn seconds_of(time: BridgeRational) -> f64 {
    if time.den == 0 {
        0.0
    } else {
        time.num as f64 / time.den as f64
    }
}

/// The keys an expression carries, on the comp's clock as they crossed, or
/// `None` for none.
pub(super) fn keys_of(keys: Option<&[BridgeKeyframe]>) -> Option<Vec<Keyframe>> {
    let keys: Vec<Keyframe> = keys?
        .iter()
        .map(|k| Keyframe {
            time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
            value: k.value,
            interp_in: k.interp_in.write(),
            interp_out: k.interp_out.write(),
        })
        .collect();
    (!keys.is_empty()).then_some(keys)
}

/// The shared body of the two samplers above: what one scalar reads at
/// `seconds`, with no expression context.
pub(super) fn sample_at(scalar: BridgeScalar, seconds: f64) -> f64 {
    match scalar {
        BridgeScalar::Layered(base,lanes) => {
            let v = sample_at(*base,seconds);
            match BridgeScalar::stack_at(&BridgeScalar::Static(v), &lanes,Rational::ZERO) {
                Ok(Animation::Layered(s)) => s.apply(v,seconds),
                _ => v,
            }
        }
        BridgeScalar::Static(value) => value,
        BridgeScalar::Keyframed(keys) => {
            let keys: Vec<Keyframe> = keys
                .iter()
                .map(|k| Keyframe {
                    time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
                    value: k.value,
                    interp_in: k.interp_in.write(),
                    interp_out: k.interp_out.write(),
                })
                .collect();
            lumit_core::anim::evaluate(&keys, seconds).unwrap_or(0.0)
        }
        BridgeScalar::Expression(expr, language, keys) => {
            // With its keys in hand it reads them as a render does, at this
            // time: a looped Retime shows the moment it is showing.
            if let Some(keys) = keys_of(keys.as_deref()) {
                let mut at = ExpressionContext::detached();
                at.comp_time = seconds;
                let slot =
                    lumit_core::expression::script::Slot::default().in_language(language.read());
                return lumit_core::expression::within_steps(
                    lumit_core::expression::INTERFACE_STEPS,
                    || {
                        lumit_core::expression::evaluate_with_keys(
                            language.read(),
                            &expr,
                            Some(Arc::new(at)),
                            slot,
                            keys,
                            seconds,
                        )
                    },
                );
            }
            lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
                lumit_core::expression::evaluate_in(language.read(), &expr, None)
            })
        }
    }
}

impl BridgeExpressionRow {
    #[frb(ignore)]
    pub(super) fn core(&self) -> lumit_core::expression::Row<'_> {
        match self {
            BridgeExpressionRow::Transform(prop) => {
                lumit_core::expression::Row::Transform(prop.core())
            }
            BridgeExpressionRow::Effect { effect, param } => lumit_core::expression::Row::Effect {
                effect: *effect,
                param,
            },
        }
    }
}

/// What a wire into `row` on `layer` carries at comp time `time`, or `None`
/// when no wire drives it. The engine reads this in the row's place, so the
/// interface shows it too (as copy 0, for a driver that reads the copy).
fn driven_value(
    layer: &LayerReference,
    time: &BridgeRational,
    row: Option<&BridgeExpressionRow>,
) -> Option<f64> {
    let Some(BridgeExpressionRow::Effect { effect, param }) = row else {
        return None;
    };
    use lumit_core::graph::{InputRef, NodeRef};
    let node = NodeRef::Effect(*effect);
    let doc = document_for(layer)?;
    let comp = doc.comp(layer.comp_id)?;
    let owner = comp.layers.iter().find(|l| l.id == layer.layer_id)?;
    owner.graph.wire_into(&InputRef::Param {
        node,
        port: param.clone(),
    })?;
    let t = Rational::new(time.num, time.den).unwrap_or(Rational::ZERO);
    let lt = lumit_core::time::layer_time(t.to_f64(), owner.start_offset.0);
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time: t.to_f64(),
        current_depth: 0,
        inputs: None,
    });
    let resolved = lumit_core::fx::drivers::resolve_drivers(&owner.graph, lt, context, None);
    match resolved.param(node, lumit_core::fx::params::ParamId::new(param))? {
        lumit_core::fx::params::Value::Float(v) => Some(f64::from(v)),
        lumit_core::fx::params::Value::Int(v) => Some(f64::from(v)),
        _ => None,
    }
}

#[frb(ignore)]
pub(super) fn sample_scalar_with_context(
    scalar: BridgeScalar,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> f64 {
    // A wire wins over whatever the row holds, as it does in the render.
    if let Some(v) = driven_value(&layer, &time, row.as_ref()) {
        return v;
    }
    let seconds = seconds_of(time);
    match scalar {
        BridgeScalar::Layered(base,lanes) => {
            let v = sample_scalar_with_context(*base,time,layer,held,row);
            match BridgeScalar::stack_at(&BridgeScalar::Static(v), &lanes,Rational::ZERO) {
                Ok(Animation::Layered(s)) => s.apply(v,seconds),
                _ => v,
            }
        }
        BridgeScalar::Static(value) => value,
        BridgeScalar::Keyframed(keys) => {
            let keys: Vec<Keyframe> = keys
                .iter()
                .map(|k| Keyframe {
                    time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
                    value: k.value,
                    interp_in: k.interp_in.write(),
                    interp_out: k.interp_out.write(),
                })
                .collect();
            lumit_core::anim::evaluate(&keys, seconds).unwrap_or(0.0)
        }
        BridgeScalar::Expression(expr, language, keys) => {
            let Some(doc) = document_for(&layer) else {
                return 0.0;
            };

            let context = Arc::new(ExpressionContext {
                document: doc.clone(),
                comp: Some(layer.comp_id),
                layer: Some(layer.layer_id),
                comp_time: Rational::new(time.num, time.den)
                    .unwrap_or(Rational::ZERO)
                    .to_f64(),
                current_depth: 0,
                inputs: None,
            });
            let slot = own_slot(&context, &expr, held, seconds, row.as_ref());
            // This runs on the interface's thread, for every row on screen.
            lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
                match keys_of(keys.as_deref()) {
                    Some(keys) => lumit_core::expression::evaluate_with_keys(
                        language.read(),
                        &expr,
                        Some(context),
                        slot,
                        keys,
                        seconds,
                    ),
                    None => lumit_core::expression::evaluate_with(
                        language.read(),
                        &expr,
                        Some(context),
                        slot,
                    ),
                }
            })
        }
    }
}

#[frb(ignore)]
pub(super) fn expression_fault(
    expression: String,
    language: BridgeExpressionLanguage,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> Option<String> {
    let doc = document_for(&layer)?;
    let context = Arc::new(ExpressionContext {
        document: doc,
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time: Rational::new(time.num, time.den)
            .unwrap_or(Rational::ZERO)
            .to_f64(),
        current_depth: 0,
        inputs: None,
    });
    let slot = own_slot(&context, &expression, held, seconds_of(time), row.as_ref());
    // On the interface's thread, as the sampler above is.
    lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
        lumit_core::expression::fault_in(language.read(), &expression, Some(context), slot)
    })
}

/// `row` is the row asking, when it is known.
fn own_slot(
    context: &ExpressionContext,
    expression: &str,
    held: Option<BridgeScalar>,
    seconds: f64,
    row: Option<&BridgeExpressionRow>,
) -> lumit_core::expression::script::Slot {
    use lumit_core::expression::{script::Slot, slot_of_row, slot_on_layer};
    // Not an expression yet, so the number it shows is what one will read.
    let own = match &held {
        Some(BridgeScalar::Expression(..)) | None => None,
        Some(number) => Some(sample_at(number.clone(), seconds)),
    };
    if let Some(row) = row {
        return slot_of_row(context, row.core(), own);
    }
    match (held, own) {
        (_, Some(own)) => Slot::new(&[own], 0, 0),
        (Some(BridgeScalar::Expression(text, _, _)), None) => slot_on_layer(context, &text),
        _ => slot_on_layer(context, expression),
    }
}
