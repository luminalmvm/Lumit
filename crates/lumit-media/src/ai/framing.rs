use super::*;

pub(super) fn drawn(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    run: Option<u32>,
    target_width: Option<u32>,
    bounds: Option<[u32; 4]>,
) -> Result<DecodedFrame, MediaError> {
    let width = target_width
        .filter(|w| *w < doc.width && *w >= 1)
        .unwrap_or(doc.width);
    let narrower = f64::from(width) / f64::from(doc.width);
    let height = ((f64::from(doc.height) * narrower).round() as u32).max(1);
    let region = match run {
        Some(run) if run & PIECE != 0 => {
            let fits = |[x, y, w, h]: [u32; 4]| {
                w >= 1
                    && h >= 1
                    && x.checked_add(w).is_some_and(|right| right <= doc.width)
                    && y.checked_add(h).is_some_and(|bottom| bottom <= doc.height)
            };
            let bounds = match bounds.filter(|given| fits(*given)) {
                Some(given) => given,
                None => piece_box_of(pdf, artboard, doc)?,
            };
            region_of(bounds, doc, (width, height))
        }
        _ => [0, 0, width, height],
    };
    render(pdf, artboard, (width, height), region)
}

pub(super) fn region_of(bounds: [u32; 4], doc: &AiArtboard, size: (u32, u32)) -> [u32; 4] {
    let [x, y, w, h] = bounds;
    let (width, height) = size;
    let across = |at: u32, side: u32, scale: f64, most: u32| {
        let from = ((f64::from(at) * scale).floor() as u32).min(most - 1);
        let to = ((f64::from(at + side) * scale).ceil() as u32).min(most);
        (from, to.saturating_sub(from).max(1))
    };
    let (x, w) = across(x, w, f64::from(width) / f64::from(doc.width), width);
    let (y, h) = across(y, h, f64::from(height) / f64::from(doc.height), height);
    [x, y, w, h]
}

pub(super) const BOX_STEP: u32 = 4;

pub(super) const BOX_MARGIN: u32 = 3;

pub(super) fn piece_box_of(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
) -> Result<[u32; 4], MediaError> {
    for step in [BOX_STEP, 1] {
        if let Some(found) = painted_box(pdf, artboard, doc, step)? {
            return Ok(found);
        }
    }
    Ok([0, 0, 1, 1])
}

pub(super) fn painted_box(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    step: u32,
) -> Result<Option<[u32; 4]>, MediaError> {
    let width = doc.width.div_ceil(step).max(1);
    let height =
        ((f64::from(doc.height) * f64::from(width) / f64::from(doc.width)).round() as u32).max(1);
    let small = render(pdf, artboard, (width, height), [0, 0, width, height])?;
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (at, px) in small.rgba.chunks_exact(4).enumerate() {
        if px.get(3).is_some_and(|a| *a > 0) {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            let (x, y) = (at % width, at / width);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right || top >= bottom {
        return Ok(None);
    }
    let (sx, sy) = (
        f64::from(doc.width) / f64::from(width),
        f64::from(doc.height) / f64::from(height),
    );
    let x0 = (f64::from(left.saturating_sub(BOX_MARGIN)) * sx).floor() as u32;
    let y0 = (f64::from(top.saturating_sub(BOX_MARGIN)) * sy).floor() as u32;
    let x1 = ((f64::from(right + BOX_MARGIN) * sx).ceil() as u32).min(doc.width);
    let y1 = ((f64::from(bottom + BOX_MARGIN) * sy).ceil() as u32).min(doc.height);
    Ok(Some([
        x0,
        y0,
        x1.saturating_sub(x0).max(1),
        y1.saturating_sub(y0).max(1),
    ]))
}
