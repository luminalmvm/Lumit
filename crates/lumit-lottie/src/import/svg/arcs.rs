use lumit_ingress::{Budget, IngressError};
use roxmltree::Document;
use svgtypes::{PathParser, PathSegment};

pub(super) fn take_arcs(doc: &Document<'_>, budget: &mut Budget) -> Result<(), IngressError> {
    for path in doc.descendants().filter_map(|node| node.attribute("d")) {
        let mut reach = 0.0;
        for segment in PathParser::from(path).map_while(Result::ok) {
            reach += travelled(&segment);
            if let PathSegment::EllipticalArc { rx, ry, .. } = segment {
                budget.take_work(pieces(rx.abs(), ry.abs(), reach))?;
            }
        }
    }
    Ok(())
}

fn travelled(segment: &PathSegment) -> f64 {
    match *segment {
        PathSegment::MoveTo { x, y, .. }
        | PathSegment::LineTo { x, y, .. }
        | PathSegment::CurveTo { x, y, .. }
        | PathSegment::SmoothCurveTo { x, y, .. }
        | PathSegment::Quadratic { x, y, .. }
        | PathSegment::SmoothQuadratic { x, y, .. }
        | PathSegment::EllipticalArc { x, y, .. } => x.abs() + y.abs(),
        PathSegment::HorizontalLineTo { x, .. } => x.abs(),
        PathSegment::VerticalLineTo { y, .. } => y.abs(),
        PathSegment::ClosePath { .. } => 0.0,
    }
}

fn pieces(rx: f64, ry: f64, reach: f64) -> u64 {
    let (thin, wide) = (rx.min(ry), rx.max(ry));
    if thin <= 0.0 {
        return 1;
    }
    let radius = wide * (reach / thin).max(1.0);
    let pieces = (12.0 * radius).powf(1.0 / 6.0).ceil().max(4.0) as u64;
    if pieces > MOST_PIECES {
        return u64::MAX / 2;
    }
    pieces
}

const MOST_PIECES: u64 = 10_000;
