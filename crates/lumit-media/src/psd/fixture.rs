#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Raw,
    Rle,
    Zip,
    ZipPredicted,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub name: String,
    pub rect: [i32; 4],
    pub rgba: Vec<u8>,
    pub opacity: u8,
    pub visible: bool,
    pub blend: [u8; 4],
    pub clipped: bool,
    pub section: Option<u32>,
    pub mask: Option<([i32; 4], u8, Vec<u8>)>,
    pub mask_flags: u8,
    pub mask_params: Vec<u8>,
    pub painted_mask: Option<([i32; 4], u8, Vec<u8>)>,
    pub packing: Packing,
    pub blocks: Vec<([u8; 4], Vec<u8>)>,
}

#[derive(Debug, Clone)]
pub enum Value {
    Number(f64),
    Switch(bool),
    Code(&'static str),
    Object(Vec<(&'static str, Value)>),
}

fn ident(out: &mut Vec<u8>, id: &str) {
    let len = if id.len() == 4 { 0 } else { id.len() as u32 };
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(id.as_bytes());
}

fn object(out: &mut Vec<u8>, items: &[(&'static str, Value)]) {
    out.extend_from_slice(&0u32.to_be_bytes());
    ident(out, "null");
    out.extend_from_slice(&(items.len() as u32).to_be_bytes());
    for (key, value) in items {
        ident(out, key);
        match value {
            Value::Number(n) => {
                out.extend_from_slice(b"doub");
                out.extend_from_slice(&n.to_be_bytes());
            }
            Value::Switch(on) => {
                out.extend_from_slice(b"bool");
                out.push(u8::from(*on));
            }
            Value::Code(code) => {
                out.extend_from_slice(b"enum");
                ident(out, "null");
                ident(out, code);
            }
            Value::Object(inner) => {
                out.extend_from_slice(b"Objc");
                object(out, inner);
            }
        }
    }
}

#[must_use]
pub fn vector_mask(corners: &[(f64, f64)]) -> ([u8; 4], Vec<u8>) {
    let mut body = [3u32.to_be_bytes(), 0u32.to_be_bytes()].concat();
    body.extend_from_slice(&[0, 0, 0, corners.len() as u8, 0, 1]);
    body.resize(body.len() + 20, 0);
    for (x, y) in corners {
        body.extend_from_slice(&1u16.to_be_bytes());
        for _ in 0..3 {
            for part in [y, x] {
                let fixed = (part * f64::from(1 << 24)).round() as i32;
                body.extend_from_slice(&fixed.to_be_bytes());
            }
        }
    }
    (*b"vmsk", body)
}

#[must_use]
pub fn described(key: [u8; 4], items: &[(&'static str, Value)]) -> ([u8; 4], Vec<u8>) {
    let mut body = vec![0; if key.starts_with(b"lfx") { 8 } else { 4 }];
    object(&mut body, items);
    body.resize(body.len().next_multiple_of(2), 0);
    (key, body)
}

impl Layer {
    #[must_use]
    pub fn fill(name: &str, colour: [f64; 3]) -> Self {
        let [red, green, blue] = colour.map(Value::Number);
        let colour = Value::Object(vec![("Rd  ", red), ("Grn ", green), ("Bl  ", blue)]);
        Self {
            blocks: vec![described(*b"SoCo", &[("Clr ", colour)])],
            ..Self::solid(name, [0, 0, 0, 0], [0; 4])
        }
    }

    #[must_use]
    pub fn solid(name: &str, rect: [i32; 4], colour: [u8; 4]) -> Self {
        let area = ((rect[2] - rect[0]) * (rect[3] - rect[1])).max(0) as usize;
        Self {
            name: name.to_owned(),
            rect,
            rgba: colour.repeat(area),
            opacity: 255,
            visible: true,
            blend: *b"norm",
            clipped: false,
            section: None,
            mask: None,
            mask_flags: 0,
            mask_params: Vec::new(),
            painted_mask: None,
            packing: Packing::Raw,
            blocks: Vec::new(),
        }
    }

    #[must_use]
    pub fn group(name: &str, header: bool) -> Self {
        Self {
            section: Some(if header { 1 } else { 3 }),
            blend: *b"pass",
            ..Self::solid(name, [0, 0, 0, 0], [0; 4])
        }
    }
}

fn pack(samples: &[u8], width: usize, depth: u16, packing: Packing) -> Vec<u8> {
    let wide: Vec<u8> = if depth == 16 {
        samples.iter().flat_map(|s| [*s, *s]).collect()
    } else {
        samples.to_vec()
    };
    let row = (width * usize::from(depth / 8)).max(1);
    let mut out = Vec::new();
    match packing {
        Packing::Raw => {
            out.extend_from_slice(&0u16.to_be_bytes());
            out.extend_from_slice(&wide);
        }
        Packing::Rle => {
            out.extend_from_slice(&1u16.to_be_bytes());
            let rows: Vec<Vec<u8>> = wide
                .chunks(row)
                .map(|line| {
                    let (last, head) = line.split_last().unwrap_or((&0, &[]));
                    let mut packed = Vec::new();
                    for run in head.chunks(128) {
                        packed.push((run.len() - 1) as u8);
                        packed.extend_from_slice(run);
                    }
                    packed.extend_from_slice(&[255, *last]);
                    packed
                })
                .collect();
            for line in &rows {
                out.extend_from_slice(&(line.len() as u16).to_be_bytes());
            }
            for line in &rows {
                out.extend_from_slice(line);
            }
        }
        Packing::Zip | Packing::ZipPredicted => {
            let mut body = wide.clone();
            if packing == Packing::ZipPredicted {
                for line in body.chunks_mut(row) {
                    if depth == 16 {
                        for x in (2..line.len()).step_by(2).rev() {
                            let delta = u16::from_be_bytes([line[x], line[x + 1]])
                                .wrapping_sub(u16::from_be_bytes([line[x - 2], line[x - 1]]));
                            line[x..x + 2].copy_from_slice(&delta.to_be_bytes());
                        }
                    } else {
                        for x in (1..line.len()).rev() {
                            line[x] = line[x].wrapping_sub(line[x - 1]);
                        }
                    }
                }
            }
            let kind: u16 = if packing == Packing::Zip { 2 } else { 3 };
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec_zlib(&body, 6));
        }
    }
    out
}

fn layer_info(layers: &[Layer], depth: u16) -> Vec<u8> {
    let mut records = Vec::new();
    let mut data = Vec::new();
    for layer in layers {
        let width = (layer.rect[3] - layer.rect[1]).max(0) as usize;
        let mut channels: Vec<(i16, Vec<u8>)> = Vec::new();
        if !layer.rgba.is_empty() {
            for (id, slot) in [(-1i16, 3usize), (0, 0), (1, 1), (2, 2)] {
                let plane: Vec<u8> = layer.rgba.chunks_exact(4).map(|px| px[slot]).collect();
                channels.push((id, pack(&plane, width, depth, layer.packing)));
            }
        }
        for (id, mask) in [(-2, &layer.mask), (-3, &layer.painted_mask)] {
            if let Some((rect, _, samples)) = mask {
                let width = (rect[3] - rect[1]).max(0) as usize;
                channels.push((id, pack(samples, width, depth, layer.packing)));
            }
        }

        for edge in layer.rect {
            records.extend_from_slice(&edge.to_be_bytes());
        }
        records.extend_from_slice(&(channels.len() as u16).to_be_bytes());
        for (id, body) in &channels {
            records.extend_from_slice(&id.to_be_bytes());
            records.extend_from_slice(&(body.len() as u32).to_be_bytes());
        }
        records.extend_from_slice(b"8BIM");
        let grouped = layer.section.is_some();
        records.extend_from_slice(if grouped { b"norm" } else { &layer.blend });
        records.push(layer.opacity);
        records.push(u8::from(layer.clipped));
        records.push(if layer.visible { 0 } else { 0x02 });
        records.push(0);

        let mut extra = Vec::new();
        match &layer.mask {
            Some((rect, default, _)) => {
                let mut more = match layer.mask_params.as_slice() {
                    [] => vec![0; 2],
                    params => [&[0; 18], params].concat(),
                };
                if let Some((rect, default, _)) = &layer.painted_mask {
                    more.resize(more.len().max(18), 0);
                    more[1] = *default;
                    more[2..18].copy_from_slice(&rect.map(i32::to_be_bytes).concat());
                }
                extra.extend_from_slice(&(18 + more.len() as u32).to_be_bytes());
                for edge in rect {
                    extra.extend_from_slice(&edge.to_be_bytes());
                }
                extra.extend_from_slice(&[*default, layer.mask_flags]);
                extra.extend_from_slice(&more);
            }
            None => extra.extend_from_slice(&0u32.to_be_bytes()),
        }
        extra.extend_from_slice(&0u32.to_be_bytes());
        extra.extend_from_slice(&[1, b'?', 0, 0]);
        let units: Vec<u16> = layer.name.encode_utf16().collect();
        let mut luni = (units.len() as u32).to_be_bytes().to_vec();
        luni.extend(units.iter().flat_map(|u| u.to_be_bytes()));
        if !luni.len().is_multiple_of(4) {
            luni.extend_from_slice(&[0, 0]);
        }
        let mut blocks = vec![(*b"luni", luni)];
        if let Some(kind) = layer.section {
            let mut body = kind.to_be_bytes().to_vec();
            if kind != 3 {
                body.extend_from_slice(b"8BIM");
                body.extend_from_slice(&layer.blend);
            }
            blocks.push((*b"lsct", body));
        }
        blocks.extend(layer.blocks.iter().cloned());
        for (key, body) in blocks {
            extra.extend_from_slice(b"8BIM");
            extra.extend_from_slice(&key);
            extra.extend_from_slice(&(body.len() as u32).to_be_bytes());
            extra.extend_from_slice(&body);
        }
        records.extend_from_slice(&(extra.len() as u32).to_be_bytes());
        records.extend_from_slice(&extra);

        for (_, body) in channels {
            data.extend_from_slice(&body);
        }
    }
    let mut info = (layers.len() as i16).to_be_bytes().to_vec();
    info.extend_from_slice(&records);
    info.extend_from_slice(&data);
    if info.len() % 2 == 1 {
        info.push(0);
    }
    info
}

#[must_use]
pub fn document(width: u32, height: u32, depth: u16, layers: &[Layer]) -> Vec<u8> {
    let mut out = b"8BPS".to_vec();
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&depth.to_be_bytes());
    out.extend_from_slice(&3u16.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());

    let info = layer_info(layers, depth);
    let mut section = Vec::new();
    if depth == 16 {
        section.extend_from_slice(&0u32.to_be_bytes());
        section.extend_from_slice(&0u32.to_be_bytes());
        section.extend_from_slice(b"8BIMLr16");
        section.extend_from_slice(&(info.len() as u32).to_be_bytes());
        section.extend_from_slice(&info);
        section.resize(section.len() + (4 - info.len() % 4) % 4, 0);
    } else {
        section.extend_from_slice(&(info.len() as u32).to_be_bytes());
        section.extend_from_slice(&info);
        section.extend_from_slice(&0u32.to_be_bytes());
    }
    out.extend_from_slice(&(section.len() as u32).to_be_bytes());
    out.extend_from_slice(&section);

    out.extend_from_slice(&0u16.to_be_bytes());
    let plane = width as usize * height as usize * usize::from(depth / 8);
    out.resize(out.len() + plane * 3, 128);
    out
}
