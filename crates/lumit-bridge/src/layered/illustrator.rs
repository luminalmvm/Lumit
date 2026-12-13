use super::*;

pub(crate) type AiShapes =
    std::collections::HashMap<(u32, usize), Vec<lumit_media::ai::paths::AiPath>>;

pub(super) fn ai_units(record: &lumit_media::ai::AiLayer) -> Vec<(Option<u32>, String, BlendMode)> {
    if record.blends.len() < 2 {
        let blend = record
            .blends
            .first()
            .map_or(BlendMode::Normal, |b| ai_blend(b));
        return vec![(None, record.name.clone(), blend)];
    }
    record
        .blends
        .iter()
        .enumerate()
        .map(|(run, blend)| {
            let name = format!("{} {}", record.name, run + 1);
            (u32::try_from(run).ok(), name, ai_blend(blend))
        })
        .collect()
}

pub(super) struct AiBuild<'a> {
    path: &'a Path,
    artboard: u32,
    size: (u32, u32),
    comp_size: (u32, u32),
    rate: FrameRate,
    out: Rational,
    items: Vec<ProjectItem>,
    piece: fn(u32) -> u32,
}

impl AiBuild<'_> {
    fn unit(
        &mut self,
        index: usize,
        run: Option<u32>,
        name: String,
        blend: BlendMode,
        within: (u32, u32),
        bounds: Option<[u32; 4]>,
    ) -> Option<Layer> {
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let mut transform = crate::edits::centred_transform(width, height, within.0, within.1);
        if let Some([left, top, ..]) = bounds {
            transform.anchor_x = Property::fixed(width * 0.5 - f64::from(left));
            transform.anchor_y = Property::fixed(height * 0.5 - f64::from(top));
        }
        let id = Uuid::now_v7();
        let at = (index, self.artboard);
        self.items
            .push(layer_item(self.path, id, at, &name, run, false));
        let mut layer =
            crate::edits::base_layer(name, LayerKind::Footage { item: id }, self.out, transform);
        layer.blend = blend;
        Some(layer)
    }

    fn shape(
        &self,
        name: String,
        path: &lumit_media::ai::paths::AiPath,
        within: (u32, u32),
    ) -> Option<Layer> {
        let contents = crate::outlines::vector_art(vec![path.clone()]);
        if contents.is_empty() {
            return None;
        }
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let transform = crate::edits::centred_transform(width, height, within.0, within.1);
        let bounds = lumit_core::shape::contents_bounds(&contents, 0.0);
        let mut layer =
            crate::edits::base_layer(name, LayerKind::Shape { contents }, self.out, transform);
        if let Some((x0, y0, ..)) = bounds {
            crate::api::assets::shift_property(&mut layer.transform.anchor_x, -x0);
            crate::api::assets::shift_property(&mut layer.transform.anchor_y, -y0);
        }
        layer.blend = ai_blend(&path.blend);
        Some(layer)
    }

    fn objects(
        &mut self,
        record: &lumit_media::ai::AiLayer,
        paths: &[lumit_media::ai::paths::AiPath],
        inside: Option<u32>,
        members: &[usize],
        within: (u32, u32),
    ) -> Vec<Layer> {
        use lumit_media::ai::AiKind;
        let sub = |at: u32| record.sublayers.get(at as usize);
        let child = |path: usize| {
            let mut at = paths.get(path)?.owner?;
            loop {
                if Some(at) == inside {
                    return None;
                }
                let parent = sub(at)?.parent;
                if parent == inside {
                    return Some(at);
                }
                at = parent?;
            }
        };
        let mut blocks: Vec<(Option<u32>, Vec<usize>)> = Vec::new();
        for &path in members {
            let holder = child(path);
            match blocks.last_mut() {
                Some((last, list)) if *last == holder => list.push(path),
                _ => blocks.push((holder, vec![path])),
            }
        }
        let (mut shapes, mut groups) = (0, 0);
        let mut out = Vec::new();
        for (holder, list) in blocks {
            let Some(at) = holder else {
                for path in list {
                    shapes += 1;
                    let one = paths.get(path).filter(|p| p.contours.len() > 1);
                    let name = match one {
                        Some(_) => format!("Compound path {shapes}"),
                        None => format!("Path {shapes}"),
                    };
                    if let Some(layer) = paths.get(path).and_then(|p| self.shape(name, p, within)) {
                        out.push(layer);
                    }
                }
                continue;
            };
            let Some(holder) = sub(at) else {
                continue;
            };
            let size = self.comp_size;
            let layers = self.objects(record, paths, Some(at), &list, size);
            if layers.is_empty() {
                continue;
            }
            let name = match holder.kind {
                AiKind::Layer => holder.name.clone(),
                AiKind::Group => {
                    groups += 1;
                    format!("Group {groups}")
                }
                AiKind::ClipGroup => {
                    groups += 1;
                    format!("Clip group {groups}")
                }
                AiKind::LivePaint => {
                    groups += 1;
                    format!("Live Paint {groups}")
                }
            };
            let mut layer = self.comp(&name, layers, within);
            layer.switches.visible = holder.visible;
            out.push(layer);
        }
        out
    }

    fn comp(&mut self, name: &str, mut layers: Vec<Layer>, within: (u32, u32)) -> Layer {
        layers.reverse();
        let inner = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: name.to_owned(),
            width: self.comp_size.0,
            height: self.comp_size.1,
            frame_rate: self.rate,
            duration: Duration(self.out),
            background: LinearColour::BLACK,
            work_area: None,
            layers,
            markers: Vec::new(),
            motion_blur: MotionBlur::default(),
            extra: serde_json::Map::new(),
        };
        let (width, height) = (f64::from(self.comp_size.0), f64::from(self.comp_size.1));
        let mut layer = crate::edits::base_layer(
            name.to_owned(),
            LayerKind::Precomp { comp: inner.id },
            self.out,
            crate::edits::centred_transform(width, height, within.0, within.1),
        );
        layer.switches.collapse = true;
        self.items.push(ProjectItem::Composition(inner.into()));
        layer
    }

    fn pieces(
        &mut self,
        index: usize,
        record: &lumit_media::ai::AiLayer,
        inside: Option<u32>,
        name: &str,
        list: &[usize],
        within: (u32, u32),
    ) -> Vec<Layer> {
        let sub = |at: u32| record.sublayers.get(at as usize);
        let child = |piece: usize| {
            let mut at = record.pieces.get(piece)?.sublayer?;
            loop {
                if Some(at) == inside {
                    return None;
                }
                let parent = sub(at)?.parent;
                if parent == inside {
                    return Some(at);
                }
                at = parent?;
            }
        };
        let mut blocks: Vec<(Option<u32>, Vec<usize>)> = Vec::new();
        for &piece in list {
            let holder = child(piece);
            match blocks.last_mut() {
                Some((last, members)) if *last == holder => members.push(piece),
                _ => blocks.push((holder, vec![piece])),
            }
        }
        let mut out = Vec::new();
        let mut groups = 0;
        for (holder, members) in blocks {
            let Some(at) = holder else {
                out.extend(self.named(index, record, name, &members, true, within));
                continue;
            };
            let Some(sublayer) = sub(at) else {
                continue;
            };
            let live_paint = sublayer.kind == lumit_media::ai::AiKind::LivePaint;
            let nests = members
                .iter()
                .any(|&p| record.pieces.get(p).is_some_and(|p| p.sublayer != Some(at)))
                || (live_paint && members.len() > 1);
            let name = {
                use lumit_media::ai::AiKind;
                match sublayer.kind {
                    AiKind::Layer => sublayer.name.clone(),
                    kind => {
                        groups += 1;
                        match kind {
                            AiKind::ClipGroup => format!("Clip group {groups}"),
                            AiKind::LivePaint => format!("Live Paint {groups}"),
                            _ => format!("Group {groups}"),
                        }
                    }
                }
            };
            if nests {
                let size = self.comp_size;
                let own = if live_paint { "Path" } else { name.as_str() };
                let layers = self.pieces(index, record, Some(at), own, &members, size);
                if layers.is_empty() {
                    continue;
                }
                let mut layer = self.comp(&name, layers, within);
                layer.switches.visible = sublayer.visible;
                out.push(layer);
            } else {
                let visible = sublayer.visible;
                out.extend(self.named(index, record, &name, &members, visible, within));
            }
        }
        out
    }

    fn named(
        &mut self,
        index: usize,
        record: &lumit_media::ai::AiLayer,
        name: &str,
        members: &[usize],
        visible: bool,
        within: (u32, u32),
    ) -> Vec<Layer> {
        let mut out = Vec::new();
        for (n, &piece) in members.iter().enumerate() {
            let Some((blend, bounds)) = record
                .pieces
                .get(piece)
                .map(|p| (ai_blend(&p.blend), p.bounds))
            else {
                continue;
            };
            let name = if members.len() > 1 {
                format!("{name} {}", n + 1)
            } else {
                name.to_owned()
            };
            let run = u32::try_from(piece).ok().map(self.piece);
            if let Some(mut layer) = self.unit(index, run, name, blend, within, bounds) {
                layer.switches.visible = visible;
                out.push(layer);
            }
        }
        out
    }
}


pub(super) fn ai_ops(
    (ai, artboard): (&AiArtboard, u32),
    (path, name): (&Path, &str),
    (how, shapes): (BridgeAiImport, &AiShapes),
    comp: Uuid,
    comp_size: (u32, u32),
    (rate, out): (FrameRate, Rational),
    first_index: usize,
) -> Vec<Op> {
    let mut build = AiBuild {
        path,
        artboard,
        size: (ai.width, ai.height),
        comp_size,
        rate,
        out,
        items: Vec::new(),
        piece: if how == BridgeAiImport::LayersAndSublayers {
            lumit_media::ai::sublayer_piece
        } else {
            lumit_media::ai::piece
        },
    };
    let mut layers = Vec::new();
    if ai.layers.is_empty() {
        layers.extend(build.unit(0, None, name.to_owned(), BlendMode::Normal, comp_size, None));
    }
    for (index, record) in ai.layers.iter().enumerate() {
        if how == BridgeAiImport::Shapes {
            let Some(paths) = shapes.get(&(artboard, index)).filter(|p| !p.is_empty()) else {
                continue;
            };
            let all: Vec<usize> = (0..paths.len()).collect();
            let inner = build.objects(record, paths, None, &all, comp_size);
            if inner.is_empty() {
                continue;
            }
            let mut layer = build.comp(&record.name, inner, comp_size);
            layer.switches.visible = record.visible;
            layers.push(layer);
            continue;
        }
        let cut = how != BridgeAiImport::Layers && !record.pieces.is_empty();
        if cut {
            let all: Vec<usize> = (0..record.pieces.len()).collect();
            let inner = build.pieces(index, record, None, &record.name, &all, comp_size);
            if inner.is_empty() {
                continue;
            }
            let mut layer = build.comp(&record.name, inner, comp_size);
            layer.switches.visible = record.visible;
            layers.push(layer);
            continue;
        }
        for (run, name, blend) in ai_units(record) {
            if let Some(mut layer) = build.unit(index, run, name, blend, comp_size, None) {
                layer.switches.visible = record.visible;
                layers.push(layer);
            }
        }
    }
    layers.reverse();
    filed(name, build.items, layers, Vec::new(), comp, first_index)
}

pub(super) fn ai_blend(name: &str) -> BlendMode {
    match name {
        "Multiply" => BlendMode::Multiply,
        "Screen" => BlendMode::Screen,
        "Overlay" => BlendMode::Overlay,
        "Darken" => BlendMode::Darken,
        "Lighten" => BlendMode::Lighten,
        "ColorDodge" => BlendMode::ColourDodge,
        "ColorBurn" => BlendMode::ColourBurn,
        "HardLight" => BlendMode::HardLight,
        "SoftLight" => BlendMode::SoftLight,
        "Difference" => BlendMode::Difference,
        "Exclusion" => BlendMode::Exclusion,
        "Hue" => BlendMode::Hue,
        "Saturation" => BlendMode::Saturation,
        "Color" => BlendMode::Colour,
        "Luminosity" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}
