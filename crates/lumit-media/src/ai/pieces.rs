use std::rc::Rc;

use super::*;

pub(super) struct Held {
    file: (std::path::PathBuf, u64, Option<std::time::SystemTime>),
    pdf: Pdf,
    doc: AiDocument,
    cuts: Vec<[Option<Option<Cuts>>; 2]>,
    tree: Option<Option<Rc<private::Tree>>>,
    agreed: Vec<Option<Option<Agreed>>>,
}

pub(super) fn hold<'a>(
    held: &'a mut Option<Held>,
    path: &Path,
) -> Result<&'a mut Held, MediaError> {
    let meta = std::fs::metadata(path)?;
    let file = (path.to_path_buf(), meta.len(), meta.modified().ok());
    if held.as_ref().is_some_and(|held| held.file == file) {
        return held.as_mut().ok_or_else(|| bad(UNREADABLE));
    }
    *held = None;
    let bytes = lumit_ingress::read_capped(path, MAX_FILE)?;
    let (pdf, doc) = guarded(move || parse(bytes))?;
    let cuts = doc.artboards.iter().map(|_| [None, None]).collect();
    let agreed = doc.artboards.iter().map(|_| None).collect();
    Ok(held.insert(Held {
        file,
        pdf,
        doc,
        cuts,
        tree: None,
        agreed,
    }))
}

pub(super) type Board<'a> = (&'a Pdf, &'a AiArtboard, &'a mut [Option<Option<Cuts>>; 2]);

pub(super) fn board(held: &mut Held, artboard: u32) -> Result<Board<'_>, MediaError> {
    let at = usize::try_from(artboard).map_err(|_| bad("no artboard"))?;
    match (held.doc.artboards.get(at), held.cuts.get_mut(at)) {
        (Some(doc), Some(cuts)) => Ok((&held.pdf, doc, cuts)),
        _ => Err(bad("no artboard")),
    }
}

pub(super) fn read_layer_held(
    held: &mut Option<Held>,
    path: &Path,
    (artboard, index, run): (u32, Option<u32>, Option<AiPart>),
    target_width: Option<u32>,
    bounds: Option<[u32; 4]>,
) -> Result<DecodedFrame, MediaError> {
    let (pdf, doc, cuts) = board(hold(held, path)?, artboard)?;
    guarded(|| {
        let picked = pick(pdf, artboard, doc, cuts, index, run)?;
        let pdf = picked.as_ref().unwrap_or(pdf);
        drawn(pdf, artboard, doc, run, target_width, bounds)
    })
}

pub(super) fn piece_box_held(
    held: &mut Option<Held>,
    path: &Path,
    (artboard, index, run): (u32, u32, AiPart),
) -> Result<[u32; 4], MediaError> {
    let (pdf, doc, cuts) = board(hold(held, path)?, artboard)?;
    guarded(|| {
        let picked = pick(pdf, artboard, doc, cuts, Some(index), Some(run))?;
        piece_box_of(picked.as_ref().unwrap_or(pdf), artboard, doc)
    })
}

pub(super) struct Agreed {
    tree: Rc<private::Tree>,
    tops: Vec<usize>,
    shift: (f64, f64),
    points: sublayers::Painted,
    paints: Vec<Vec<runs::Paint>>,
}

fn tree_of(pdf: &Pdf) -> Option<Rc<private::Tree>> {
    private::tree(&private::text(pdf)?).map(Rc::new)
}

pub(super) type Looked<'a> = (&'a Pdf, &'a AiArtboard, Option<&'a Agreed>);

pub(super) fn looked(held: &mut Held, artboard: u32) -> Result<Looked<'_>, MediaError> {
    let at = usize::try_from(artboard).map_err(|_| bad("no artboard"))?;
    let (pdf, tree) = (&held.pdf, &mut held.tree);
    let (Some(doc), Some(known)) = (held.doc.artboards.get(at), held.agreed.get_mut(at)) else {
        return Err(bad("no artboard"));
    };
    let page = page(pdf, artboard)?;
    let known = known.get_or_insert_with(|| {
        let tree = tree.get_or_insert_with(|| tree_of(pdf)).clone()?;
        agreed(tree, page, doc)
    });
    Ok((pdf, doc, known.as_ref()))
}

pub(super) fn describe_shapes(
    held: &mut Option<Held>,
    path: &Path,
) -> Result<AiDocument, MediaError> {
    let held = hold(held, path)?;
    guarded(|| {
        let mut doc = held.doc.clone();
        for (artboard, board) in (0u32..).zip(doc.artboards.iter_mut()) {
            if let Ok((_, _, Some(agreed))) = looked(held, artboard) {
                for (layer, top) in board.layers.iter_mut().zip(&agreed.tops) {
                    layer.sublayers = inside(&agreed.tree, *top).1;
                }
            }
        }
        Ok(doc)
    })
}

fn agreed(tree: Rc<private::Tree>, page: &Page<'_>, doc: &AiArtboard) -> Option<Agreed> {
    let tops: Vec<usize> = (0..tree.nodes.len())
        .filter(|n| tree.nodes.get(*n).is_some_and(|n| n.parent.is_none()))
        .collect();
    let same = tops.len() == doc.layers.len()
        && tops.iter().zip(&doc.layers).all(|(n, layer)| {
            tree.nodes
                .get(*n)
                .is_some_and(|n| n.name.trim() == layer.name.trim())
        });
    if !same {
        return None;
    }
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    let points = sublayers::painted_points(page, data, &ops);
    let mut by_switch = layer_paints(page, data, &ops);
    let paints: Vec<Vec<runs::Paint>> = doc
        .layers
        .iter()
        .map(|layer| by_switch.remove(&layer.switch).unwrap_or_default())
        .collect();
    let sides: Vec<_> = tops
        .iter()
        .zip(&paints)
        .map(|(top, list)| {
            let a = tree
                .leaves
                .iter()
                .filter(|leaf| tree.top(leaf.node) == *top)
                .map(|leaf| leaf.at.map(|[x, y]| hayro::kurbo::Point::new(x, y)))
                .collect();
            let b = list
                .iter()
                .flat_map(|paint| {
                    points
                        .get(&paint.op)
                        .map(|l| l.iter().map(|s| s.at).collect::<Vec<_>>())
                        .unwrap_or_default()
                })
                .collect();
            (a, b)
        })
        .collect();
    let shift = sublayers::shift(&sides)?;
    Some(Agreed {
        tree,
        tops,
        shift,
        points,
        paints,
    })
}

#[allow(clippy::type_complexity)]
pub(super) fn cut(
    pdf: &Pdf,
    page: &Page<'_>,
    doc: &AiArtboard,
    groups: bool,
) -> Option<(
    Rc<private::Tree>,
    Vec<usize>,
    Vec<Option<(sublayers::Cut, Vec<runs::Paint>)>>,
)> {
    let Agreed {
        tree,
        tops,
        shift,
        points,
        paints,
    } = agreed(tree_of(pdf)?, page, doc)?;
    let cuts = tops
        .iter()
        .zip(paints)
        .map(|(top, list)| {
            let inside = tree
                .nodes
                .iter()
                .any(|n| n.parent == Some(*top) && (groups || n.kind == private::Kind::Layer));
            if !inside {
                return None;
            }
            let cut = sublayers::pieces(&tree, *top, &list, &points, shift, groups)?;
            Some((cut, list))
        })
        .collect();
    Some((tree, tops, cuts))
}

pub(super) fn inside(tree: &private::Tree, top: usize) -> (Vec<usize>, Vec<AiSublayer>) {
    let nodes: Vec<usize> = (0..tree.nodes.len())
        .filter(|n| *n != top && tree.top(*n) == top)
        .collect();
    let local = |node: usize| {
        nodes
            .iter()
            .position(|n| *n == node)
            .and_then(|at| u32::try_from(at).ok())
    };
    let list = nodes
        .iter()
        .filter_map(|n| tree.nodes.get(*n))
        .map(|n| AiSublayer {
            name: n.name.clone(),
            visible: n.visible,
            parent: n.parent.filter(|p| *p != top).and_then(local),
            kind: match n.kind {
                private::Kind::Layer => AiKind::Layer,
                private::Kind::Group => AiKind::Group,
                private::Kind::ClipGroup => AiKind::ClipGroup,
                private::Kind::LivePaint => AiKind::LivePaint,
            },
        })
        .collect();
    (nodes, list)
}

pub(super) type Told = (sublayers::Starts, Vec<Option<u32>>, Vec<String>);

pub(super) fn objects(
    page: &Page<'_>,
    doc: &AiArtboard,
    agreed: Option<&Agreed>,
    keep: usize,
) -> Option<Told> {
    let read;
    let (paints, points) = match agreed {
        Some(agreed) => (agreed.paints.get(keep)?, &agreed.points),
        None => {
            let data = page.page_stream()?;
            let ops = runs::ops(data)?;
            let mut paints = layer_paints(page, data, &ops);
            let mine = paints.remove(&doc.layers.get(keep)?.switch);
            let points = sublayers::painted_points(page, data, &ops);
            read = (mine.unwrap_or_default(), points);
            (&read.0, &read.1)
        }
    };
    let (b, of, _) = sublayers::flattened(paints, points);
    let blends = of
        .iter()
        .map(|at| paints.get(*at).map(|p| p.blend.clone()).unwrap_or_default())
        .collect();
    let held = agreed.and_then(|agreed| {
        let top = *agreed.tops.get(keep)?;
        let (nodes, _) = inside(&agreed.tree, top);
        let by = |leaf: &private::Leaf| leaf.object;
        let owner = sublayers::owners(&agreed.tree, top, &b, agreed.shift, by, false)?;
        let local = |node: Option<usize>| {
            let at = nodes.iter().position(|n| Some(*n) == node)?;
            u32::try_from(at).ok()
        };
        Some(owner.into_iter().map(local).collect())
    });
    let held = held.unwrap_or_else(|| vec![None; b.len()]);
    Some((b, held, blends))
}

pub(super) fn describe_sublayers(pdf: &Pdf, doc: &mut AiDocument, groups: bool) {
    for (artboard, board) in (0u32..).zip(doc.artboards.iter_mut()) {
        if let Ok(page) = page(pdf, artboard) {
            describe_board(pdf, (page, artboard), board, groups);
        }
    }
}

pub(super) fn describe_board(
    pdf: &Pdf,
    (page, artboard): (&Page<'_>, u32),
    doc: &mut AiArtboard,
    groups: bool,
) {
    let Some((tree, tops, cuts)) = cut(pdf, page, doc, groups) else {
        return;
    };
    let whole = doc.clone();
    for (keep, ((layer, top), cut)) in doc.layers.iter_mut().zip(tops).zip(cuts).enumerate() {
        let (nodes, list) = inside(&tree, top);
        layer.sublayers = list;
        let Some((cut, paints)) = cut else {
            continue;
        };
        let bounds = |piece: usize| {
            let piece = u32::try_from(piece).ok()?;
            let (content, forms) = piece_of(pdf, page, &cut, &paints, piece)?;
            let bytes = only(pdf, page, &whole, keep, Some(content), forms).ok()?;
            let alone = Pdf::new(bytes).ok()?;
            piece_box_of(&alone, artboard, &whole).ok()
        };
        let boxes: Vec<Option<[u32; 4]>> = (0..cut.pieces.len()).map(bounds).collect();
        let local = |node: usize| {
            nodes
                .iter()
                .position(|n| *n == node)
                .and_then(|at| u32::try_from(at).ok())
        };
        layer.pieces = cut
            .pieces
            .into_iter()
            .zip(boxes)
            .map(|(piece, bounds)| AiPiece {
                sublayer: local(piece.node),
                blend: piece.blend,
                bounds,
            })
            .collect();
    }
}

pub(super) type Rewritten = (i32, i32, Vec<u8>);

pub(super) fn piece_of(
    pdf: &Pdf,
    page: &Page<'_>,
    cut: &sublayers::Cut,
    paints: &[runs::Paint],
    piece: u32,
) -> Option<(Vec<u8>, Vec<Rewritten>)> {
    let piece = usize::try_from(piece)
        .ok()
        .filter(|p| *p < cut.pieces.len())?;
    let data = page.page_stream()?;
    let ops = runs::ops(data)?;
    let mut drop: Vec<usize> = Vec::new();
    let mut inner: std::collections::BTreeMap<(i32, i32), Vec<usize>> =
        std::collections::BTreeMap::new();
    let mut of_paint: Vec<Vec<usize>> = vec![Vec::new(); paints.len()];
    for (j, at) in cut.of.iter().enumerate() {
        if let Some(list) = of_paint.get_mut(*at) {
            list.push(j);
        }
    }
    for (paint, mine) in paints.iter().zip(&of_paint) {
        let kept = mine.iter().filter(|j| cut.which.get(**j) == Some(&piece));
        match kept.count() {
            0 => drop.push(paint.op),
            n if n == mine.len() => {}
            _ => {
                for j in mine.iter().filter(|j| cut.which.get(**j) != Some(&piece)) {
                    if let Some((form, index)) = cut.spots.get(*j).and_then(|s| s.inside.last()) {
                        inner.entry(*form).or_default().push(*index);
                    }
                }
            }
        }
    }
    drop.sort_unstable();
    let mut forms = Vec::new();
    for ((number, generation), mut gone) in inner {
        gone.sort_unstable();
        gone.dedup();
        let id = ObjectIdentifier::new(number, generation);
        let stream: Stream<'_> = pdf.xref().get(id)?;
        let body = stream.decoded().ok()?;
        let form_ops = runs::ops(&body)?;
        let body = runs::without(&body, &form_ops, &gone);
        forms.push((number, generation, restream(stream.dict().data(), &body)?));
    }
    Some((runs::without(data, &ops, &drop), forms))
}

pub(super) fn restream(dict: &[u8], body: &[u8]) -> Option<Vec<u8>> {
    let inner = dict.strip_prefix(b"<<")?;
    let end = inner.len().checked_sub(2)?;
    let inner = inner.get(..end).filter(|_| inner.ends_with(b">>"))?;
    let mut kept: Vec<u8> = Vec::with_capacity(inner.len());
    let mut at = 0;
    while at < inner.len() {
        let Some(&b) = inner.get(at) else { break };
        if b.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let key_end = pdf_token_end(inner, at)?;
        let value_start = skip_space(inner, key_end);
        let mut value_end = pdf_token_end(inner, value_start)?;
        let after = skip_space(inner, value_end);
        if let Some(second) = pdf_token_end(inner, after) {
            let r = skip_space(inner, second);
            if inner.get(r) == Some(&b'R')
                && inner
                    .get(value_start..value_end)?
                    .iter()
                    .all(u8::is_ascii_digit)
                && inner.get(after..second)?.iter().all(u8::is_ascii_digit)
            {
                value_end = r + 1;
            }
        }
        let key = inner.get(at..key_end)?;
        if !matches!(key, b"/Length" | b"/Filter" | b"/DecodeParms") {
            kept.extend_from_slice(inner.get(at..value_end)?);
            kept.push(b' ');
        }
        at = value_end;
    }
    let mut out = format!(
        "<<{}/Length {}>>\nstream\n",
        String::from_utf8_lossy(&kept),
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendstream");
    Some(out)
}

pub(super) fn skip_space(data: &[u8], mut at: usize) -> usize {
    while data.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

pub(super) fn pdf_token_end(data: &[u8], at: usize) -> Option<usize> {
    let first = *data.get(at)?;
    let delimiter = |b: u8| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b);
    match first {
        b'/' => {
            let mut end = at + 1;
            while data.get(end).is_some_and(|b| !delimiter(*b)) {
                end += 1;
            }
            Some(end)
        }
        b'(' => {
            let (mut depth, mut end) = (0usize, at);
            while let Some(&b) = data.get(end) {
                end += 1;
                match b {
                    b'\\' => end += 1,
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(end);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        b'<' if data.get(at + 1) == Some(&b'<') => {
            let mut end = at + 2;
            loop {
                end = skip_space(data, end);
                if data.get(end..end + 2) == Some(b">>") {
                    return Some(end + 2);
                }
                end = pdf_token_end(data, end)?;
            }
        }
        b'<' => Some(at + data.get(at..)?.iter().position(|b| *b == b'>')? + 1),
        b'[' => {
            let mut end = at + 1;
            loop {
                end = skip_space(data, end);
                if data.get(end) == Some(&b']') {
                    return Some(end + 1);
                }
                end = pdf_token_end(data, end)?;
            }
        }
        _ => {
            let mut end = at;
            while data.get(end).is_some_and(|b| !delimiter(*b)) {
                end += 1;
            }
            (end > at).then_some(end)
        }
    }
}

pub(super) type Cuts = Vec<Option<(sublayers::Cut, Vec<runs::Paint>)>>;

pub(super) fn pick(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    cuts: &mut [Option<Option<Cuts>>; 2],
    index: Option<u32>,
    run: Option<AiPart>,
) -> Result<Option<Pdf>, MediaError> {
    let Some(index) = index.filter(|_| !doc.layers.is_empty()) else {
        return Ok(None);
    };
    let page = page(pdf, artboard)?;
    let keep = usize::try_from(index)
        .ok()
        .filter(|keep| *keep < doc.layers.len())
        .ok_or_else(|| bad("no such layer"))?;
    let (content, forms) = match run {
        Some(AiPart::Piece { index, groups }) => {
            let cuts = cuts[usize::from(!groups)]
                .get_or_insert_with(|| cut(pdf, page, doc, groups).map(|(_, _, cuts)| cuts));
            let (content, forms) = cuts
                .as_ref()
                .and_then(|cuts| cuts.get(keep))
                .and_then(Option::as_ref)
                .and_then(|(cut, paints)| piece_of(pdf, page, cut, paints, index))
                .ok_or_else(|| bad("the layers can't be told apart"))?;
            (Some(content), forms)
        }
        Some(AiPart::BlendRun(run)) => {
            let content = one_run(page, doc, keep, run).ok_or_else(|| bad("no such layer"))?;
            (Some(content), Vec::new())
        }
        None => (None, Vec::new()),
    };
    let picked = Pdf::new(only(pdf, page, doc, keep, content, forms)?)
        .map_err(|_| bad("the layers can't be told apart"))?;
    if !took(&picked, doc.layers.len()) {
        return Err(bad("the layers can't be told apart"));
    }
    Ok(Some(picked))
}
