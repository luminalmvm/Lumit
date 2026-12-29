use super::*;
use lumit_core::model::Composition;
use web_time::{Duration, Instant};

const LONGEST: Duration = Duration::from_secs(10);

#[derive(Clone, Copy)]
pub struct Blame {
    pub layer: Uuid,
    pub frame: usize,
}

pub(super) fn find(
    doc: &Arc<Document>,
    comp_id: Uuid,
    span: &frame::Span,
    drawn: usize,
    spec: &ExportSpec,
) -> Option<(Blame, String)> {
    let until = Instant::now() + LONGEST;
    let mut renderer = None;
    let mut draws = |doc: &Arc<Document>| {
        let fine = Instant::now() < until
            && draw(&mut renderer, doc, comp_id, span, drawn, spec).is_some();
        if !fine {
            done(renderer.take());
        }
        fine
    };
    if draws(doc) || draws(doc) {
        done(renderer);
        return None;
    }
    let mut without = |change: &dyn Fn(&mut Composition)| {
        let mut copy = Document::clone(doc);
        copy.comp_mut(comp_id).map(change);
        draws(&Arc::new(copy))
    };
    let comp = doc.comp(comp_id)?;
    let (at, layer) = comp.layers.iter().enumerate().find(|(at, layer)| {
        layer.switches.visible && without(&|c| c.layers[*at].switches.visible = false)
    })?;
    let effect = layer.effects.iter().enumerate().find(|(n, effect)| {
        effect.enabled && without(&|c| c.layers[at].effects[*n].enabled = false)
    });
    done(renderer);
    let words = match effect {
        Some((_, effect)) => format!(
            "{} on {}",
            lumit_core::fx::names::name_of(effect),
            layer.name
        ),
        None => layer.name.clone(),
    };
    let blame = Blame {
        layer: layer.id,
        frame: span.shown(drawn),
    };
    Some((blame, words))
}

fn done(renderer: Option<crate::headless::HeadlessRenderer>) {
    if let Some(renderer) = renderer {
        renderer.ledger().end_export();
    }
}

fn draw(
    renderer: &mut Option<crate::headless::HeadlessRenderer>,
    doc: &Arc<Document>,
    comp: Uuid,
    span: &frame::Span,
    drawn: usize,
    spec: &ExportSpec,
) -> Option<()> {
    let renderer = match renderer {
        Some(renderer) => renderer,
        None => renderer.insert(write::renderer(doc, spec).ok()?),
    };
    renderer.keep_time(span.clock);
    renderer.watch_faults();
    let _ = crate::gpufx::ofx::take_missed();
    let quality = spec.render.quality;
    let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (read, _) = renderer.start_preview_as(doc, comp, drawn as u64, quality, None)?;
        renderer.finish_preview(read)
    }));
    let fine = matches!(picture, Ok(Ok(_)))
        && renderer.faults().is_none()
        && crate::gpufx::ofx::take_missed().is_none()
        && !renderer.device_lost();
    fine.then_some(())
}
