use std::io::Read;

use hayro::hayro_syntax::object::{Dict, Stream};
use hayro::hayro_syntax::Pdf;

pub(super) const MAX_TEXT: usize = 512 << 20;

const MAX_LEAVES: usize = 1 << 21;

pub(super) fn text(pdf: &Pdf) -> Option<Vec<u8>> {
    let page = pdf.pages().iter().next()?;
    let private = page
        .raw()
        .get::<Dict<'_>>("PieceInfo")?
        .get::<Dict<'_>>("Illustrator")?
        .get::<Dict<'_>>("Private")?;
    let mut parts: Vec<(u32, Stream<'_>)> = Vec::new();
    for key in private.keys() {
        let Some(number) = key.as_str().strip_prefix("AIPrivateData") else {
            continue;
        };
        let (Ok(number), Some(stream)) = (
            number.parse::<u32>(),
            private.get::<Stream<'_>>(key.as_ref()),
        ) else {
            continue;
        };
        parts.push((number, stream));
    }
    if parts.is_empty() {
        return None;
    }
    parts.sort_by_key(|(number, _)| *number);
    let mut packed = Vec::new();
    for (_, stream) in &parts {
        let data = stream.decoded().ok()?;
        if packed.len() + data.len() > MAX_TEXT {
            return None;
        }
        packed.extend_from_slice(&data);
    }
    unpack(&packed)
}

pub(super) fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    const ZSTD: &[u8] = b"%AI24_ZStandard_Data";
    const ZLIB: &[u8] = b"%AI12_CompressedData";
    if let Some(at) = find(packed, ZSTD) {
        return unzstd(packed.get(at + ZSTD.len()..)?);
    }
    if let Some(at) = find(packed, ZLIB) {
        let body = packed.get(at + ZLIB.len()..)?;
        return miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(body, MAX_TEXT).ok();
    }
    packed.starts_with(b"%!PS-Adobe").then(|| packed.to_vec())
}

fn unzstd(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        {
            let mut frame = ruzstd::decoding::StreamingDecoder::new(&mut data).ok()?;
            let room = (MAX_TEXT - out.len()) as u64 + 1;
            (&mut frame).take(room).read_to_end(&mut out).ok()?;
        }
        if out.len() > MAX_TEXT {
            return None;
        }
        if data.len() < 4 {
            break;
        }
    }
    Some(out)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Kind {
    #[default]
    Layer,
    Group,
    ClipGroup,
    LivePaint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Node {
    pub name: String,
    pub visible: bool,
    pub parent: Option<usize>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Leaf {
    pub node: usize,
    pub object: usize,
    pub at: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Tree {
    pub nodes: Vec<Node>,
    pub leaves: Vec<Leaf>,
}

impl Tree {
    pub fn top(&self, mut node: usize) -> usize {
        while let Some(parent) = self.nodes.get(node).and_then(|n| n.parent) {
            node = parent;
        }
        node
    }

    pub fn shown(&self, mut node: usize) -> bool {
        while let Some(n) = self.nodes.get(node) {
            if n.parent.is_none() {
                return true;
            }
            if !n.visible {
                return false;
            }
            node = n.parent.unwrap_or(node);
        }
        true
    }
}

pub(super) fn tree(text: &[u8]) -> Option<Tree> {
    let mut tree = Tree::default();
    let mut open: Vec<usize> = Vec::new();
    let mut started = false;
    let mut closed: Option<usize> = None;
    let mut first: Option<[f64; 2]> = None;
    let mut compound = 0usize;
    let mut compound_first: Option<[f64; 2]> = None;
    let mut compound_painted = false;

    let mut at = 0;
    while at < text.len() {
        let end = text
            .get(at..)?
            .iter()
            .position(|b| matches!(b, b'\n' | b'\r'))
            .map_or(text.len(), |n| at + n);
        let line = text.get(at..end)?;
        at = end;
        while matches!(text.get(at), Some(b'\n' | b'\r')) {
            at += 1;
        }

        if line.starts_with(b"%") {
            if line.starts_with(b"%%BeginData:") {
                let count: String = line[12..]
                    .iter()
                    .skip_while(|b| b.is_ascii_whitespace())
                    .take_while(|b| b.is_ascii_digit())
                    .map(|b| char::from(*b))
                    .collect();
                at = at
                    .saturating_add(count.parse::<usize>().ok()?)
                    .min(text.len());
            } else if line.starts_with(b"%AI5_BeginLayer") {
                started = true;
                while open
                    .last()
                    .and_then(|n| tree.nodes.get(*n))
                    .is_some_and(|n| n.kind != Kind::Layer)
                {
                    open.pop();
                }
                closed = None;
                tree.nodes.push(Node {
                    name: String::new(),
                    visible: true,
                    parent: open.last().copied(),
                    kind: Kind::Layer,
                });
                open.push(tree.nodes.len() - 1);
            } else if line.starts_with(b"%AI5_EndLayer") {
                while open.last().and_then(|n| tree.nodes.get(*n))?.kind != Kind::Layer {
                    open.pop();
                }
                open.pop()?;
                closed = None;
            } else if line.starts_with(b"%AI5_BeginRaster") {
                if let Some((node, object)) = holders(&tree, &open) {
                    tree.leaves.push(Leaf {
                        node,
                        object,
                        at: None,
                    });
                }
            } else if started && open.is_empty() && line.starts_with(b"%%PageTrailer") {
                break;
            }
            if tree.nodes.len() + tree.leaves.len() > MAX_LEAVES {
                return None;
            }
            continue;
        }
        let Some((node, object)) = holders(&tree, &open) else {
            continue;
        };
        let (words, name) = words(line);
        let mut numbers: Vec<f64> = Vec::new();
        for word in words {
            if let Some(n) = std::str::from_utf8(word)
                .ok()
                .and_then(|w| w.parse::<f64>().ok())
            {
                numbers.push(n);
                continue;
            }
            match word {
                b"Lb" => {
                    if let Some(n) = tree.nodes.get_mut(node) {
                        n.visible = numbers.first().is_none_or(|v| *v != 0.0);
                    }
                }
                b"Ln" => {
                    if let (Some(n), Some(name)) = (tree.nodes.get_mut(node), &name) {
                        n.name.clone_from(name);
                    }
                }
                b"m" => {
                    if let (None, [.., x, y]) = (first, numbers.as_slice()) {
                        first = Some([*x, *y]);
                    }
                }
                b"f" | b"F" | b"s" | b"S" | b"b" | b"B" => {
                    if compound > 0 {
                        compound_painted = true;
                        compound_first = compound_first.or(first);
                    } else if first.is_some() {
                        tree.leaves.push(Leaf {
                            node,
                            object,
                            at: first,
                        });
                    }
                    first = None;
                }
                b"n" | b"N" | b"h" | b"H" => {
                    if compound > 0 {
                        compound_first = compound_first.or(first);
                    }
                    first = None;
                }
                b"*u" => {
                    if compound == 0 {
                        compound_first = None;
                        compound_painted = false;
                    }
                    compound += 1;
                }
                b"*U" => {
                    compound = compound.saturating_sub(1);
                    if compound == 0 && compound_painted {
                        tree.leaves.push(Leaf {
                            node,
                            object,
                            at: compound_first,
                        });
                    }
                }
                b"XP" if name.as_deref() == Some("Adobe Planar Group") => {
                    let art = closed
                        .take()
                        .filter(|g| tree.nodes.get(*g).is_some_and(|g| g.parent == Some(object)));
                    if let Some(art) = art {
                        live_paint(&mut tree, art);
                    }
                }
                b"u" | b"q" => {
                    tree.nodes.push(Node {
                        name: String::new(),
                        visible: true,
                        parent: Some(object),
                        kind: if word == b"q" {
                            Kind::ClipGroup
                        } else {
                            Kind::Group
                        },
                    });
                    open.push(tree.nodes.len() - 1);
                    closed = None;
                }
                b"U" | b"Q"
                    if tree
                        .nodes
                        .get(object)
                        .is_some_and(|n| n.kind != Kind::Layer) =>
                {
                    closed = open.pop();
                }
                _ => {}
            }
            numbers.clear();
            if tree.leaves.len() > MAX_LEAVES {
                return None;
            }
        }
    }
    open.is_empty().then_some(tree)
}

fn live_paint(tree: &mut Tree, art: usize) {
    if let Some(node) = tree.nodes.get_mut(art) {
        node.kind = Kind::LivePaint;
    }
    let within = |tree: &Tree, mut node: usize| loop {
        if node == art {
            return true;
        }
        match tree.nodes.get(node) {
            Some(n) if n.kind != Kind::Layer => match n.parent {
                Some(parent) => node = parent,
                None => return false,
            },
            _ => return false,
        }
    };
    for at in (0..tree.leaves.len()).rev() {
        let Some(object) = tree.leaves.get(at).map(|l| l.object) else {
            break;
        };
        if !within(tree, object) {
            break;
        }
        if let Some(leaf) = tree.leaves.get_mut(at) {
            leaf.object = art;
        }
    }
}

fn holders(tree: &Tree, open: &[usize]) -> Option<(usize, usize)> {
    let object = *open.last()?;
    let node = open
        .iter()
        .rev()
        .find(|n| tree.nodes.get(**n).is_some_and(|n| n.kind == Kind::Layer))?;
    Some((*node, object))
}

fn words(line: &[u8]) -> (Vec<&[u8]>, Option<String>) {
    let mut out = Vec::new();
    let mut string = None;
    let mut at = 0;
    while at < line.len() {
        match line.get(at) {
            Some(b'%') => break,
            Some(b'(') => {
                let (text, end) = ps_string(line, at);
                string = Some(text);
                at = end;
            }
            Some(b) if b.is_ascii_whitespace() || matches!(b, b'[' | b']' | b'{' | b'}') => {
                at += 1;
            }
            Some(_) => {
                let start = at;
                while let Some(b) = line.get(at) {
                    if b.is_ascii_whitespace() || matches!(b, b'(' | b'%' | b'[' | b']') {
                        break;
                    }
                    at += 1;
                }
                out.extend(line.get(start..at));
            }
            None => break,
        }
    }
    (out, string)
}

fn ps_string(line: &[u8], mut at: usize) -> (String, usize) {
    let mut bytes = Vec::new();
    let mut depth = 0usize;
    while let Some(&b) = line.get(at) {
        at += 1;
        match b {
            b'(' => {
                depth += 1;
                if depth == 1 {
                    continue;
                }
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            b'\\' => {
                let Some(&next) = line.get(at) else {
                    break;
                };
                at += 1;
                let plain = match next {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'b' => 8,
                    b'f' => 12,
                    b'0'..=b'7' => {
                        let mut value = u32::from(next - b'0');
                        for _ in 0..2 {
                            match line.get(at) {
                                Some(d @ b'0'..=b'7') => {
                                    value = value * 8 + u32::from(d - b'0');
                                    at += 1;
                                }
                                _ => break,
                            }
                        }
                        u8::try_from(value & 0xff).unwrap_or(b'?')
                    }
                    other => other,
                };
                bytes.push(plain);
                continue;
            }
            _ => {}
        }
        bytes.push(b);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => e.into_bytes().iter().map(|b| char::from(*b)).collect(),
    };
    (text, at)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const SAMPLE: &[u8] = b"%!PS-Adobe-3.0\n%AI9_BeginArtStyles\n0 0 m\nf\n%AI9_EndArtStyles\n\
        %AI5_BeginLayer\n1 1 1 1 0 0 1 3 79 79 255 0 50 0 Lb\n(Back) Ln\n\
        0 A\n10 20 m\n30 20 L\nf\n\
        %AI5_BeginLayer\n0 1 1 1 0 0 1 3 79 79 255 0 50 0 Lb\n(Sky \\(blue\\)) Ln\n\
        *u\n1 2 m\n3 4 L\nf\n5 6 m\nf\n*U\n%_9 9 m\n%_f\n\
        %AI5_EndLayer--\n\
        %AI5_BeginLayer\n1 1 1 1 0 0 1 3 79 79 255 0 50 0 Lb\n(Sun) Ln\n\
        7 8 m 9 9 L S\n%AI5_BeginRaster\n%%BeginData: 6\nXI\nf m\n%AI5_EndRaster\n\
        %AI5_EndLayer--\n%AI5_EndLayer--\n%%PageTrailer\n0 0 m\nf\n";

    #[test]
    fn the_layers_nest_and_each_painted_object_is_found() {
        let tree = tree(SAMPLE).unwrap();
        let nodes: Vec<(&str, bool, Option<usize>)> = tree
            .nodes
            .iter()
            .map(|n| (n.name.as_str(), n.visible, n.parent))
            .collect();
        assert_eq!(
            nodes,
            [
                ("Back", true, None),
                ("Sky (blue)", false, Some(0)),
                ("Sun", true, Some(0))
            ]
        );
        assert_eq!(
            tree.leaves,
            [
                Leaf {
                    node: 0,
                    object: 0,
                    at: Some([10.0, 20.0])
                },
                Leaf {
                    node: 1,
                    object: 1,
                    at: Some([1.0, 2.0])
                },
                Leaf {
                    node: 2,
                    object: 2,
                    at: Some([7.0, 8.0])
                },
                Leaf {
                    node: 2,
                    object: 2,
                    at: None
                },
            ],
            "a compound path is one object, and a picture's bytes are passed over"
        );
        assert_eq!(tree.top(2), 0);
        assert!(!tree.shown(1) && tree.shown(2));
    }

    #[test]
    fn groups_hold_their_objects_and_live_paint_holds_all_of_its_art() {
        let text = b"%AI5_BeginLayer\n(Ink) Ln\n\
            u\n1 1 m\nf\nU\n\
            %_u\n%_9 9 m\n%_S\n%_U\n\
            u\nu\n2 2 m\nf\n3 3 m\nf\nU\nu\nU\nU\n(Adobe Planar Group) 1 0 0 XP\n\
            4 4 m\nf\n%AI5_EndLayer--\n";
        let tree = tree(text).unwrap();
        let kinds: Vec<(Kind, Option<usize>)> =
            tree.nodes.iter().map(|n| (n.kind, n.parent)).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Layer, None),
                (Kind::Group, Some(0)),
                (Kind::LivePaint, Some(0)),
                (Kind::Group, Some(2)),
                (Kind::Group, Some(2)),
            ]
        );
        let held: Vec<(usize, usize)> = tree.leaves.iter().map(|l| (l.node, l.object)).collect();
        assert_eq!(
            held,
            [(0, 1), (0, 2), (0, 2), (0, 0)],
            "the Live Paint's art is in it directly, its hidden source left out"
        );
    }

    #[test]
    fn layers_that_dont_nest_are_refused() {
        assert!(tree(b"%AI5_BeginLayer\n(A) Ln\n").is_none());
        assert!(tree(b"%AI5_EndLayer--\n").is_none());
    }

    #[test]
    fn both_packings_unpack() {
        let plain = b"%!PS-Adobe-3.0 hello".to_vec();
        let zlib = miniz_oxide::deflate::compress_to_vec_zlib(&plain, 6);
        let mut packed = b"%AI12_CompressedData".to_vec();
        packed.extend_from_slice(&zlib);
        assert_eq!(unpack(&packed).unwrap(), plain);
        let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x20, plain.len() as u8];
        let header = ((plain.len() as u32) << 3) | 1;
        frame.extend_from_slice(&header.to_le_bytes()[..3]);
        frame.extend_from_slice(&plain);
        let mut packed = b"%AI24_ZStandard_Data".to_vec();
        packed.extend_from_slice(&frame);
        assert_eq!(unpack(&packed).unwrap(), plain);
        assert!(unpack(b"nothing").is_none());
    }

    #[test]
    fn a_damaged_text_never_panics() {
        for cut in 0..SAMPLE.len() {
            let _ = tree(&SAMPLE[..cut]);
        }
        let _ = unpack(b"%AI24_ZStandard_Data\x28\xb5\x2f\xfd\xff\xff");
        let _ = unpack(b"%AI12_CompressedData\x78\x9c\xff");
    }
}
