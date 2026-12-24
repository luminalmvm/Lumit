use super::*;

pub(super) fn layer_rgba<R: Read + Seek>(
    doc: &PsdDocument,
    r: &mut Reader<R>,
    budget: &mut Budget,
    index: usize,
) -> Result<Vec<u8>, MediaError> {
    let layer = doc.layers.get(index).ok_or_else(|| bad("no such layer"))?;
    let (width, height) = (u64::from(doc.width), u64::from(doc.height));
    let sample = doc.sample();
    let bytes = checked_usize(checked_raster_bytes(width, height, 4, sample as u64)?)?;
    let mut out = budget.vec_with_capacity::<u8>(bytes)?;
    out.resize(bytes, 0);
    let flood = match layer.fill() {
        None if layer.floods() => Some([255.0; 3]),
        fill => fill,
    };
    if !layer.has_pixels() && flood.is_none() {
        return Ok(out);
    }

    if let Some([red, green, blue]) = flood {
        let wide = [red, green, blue, 255.0].map(|c| ((c * 257.0).round() as u16).to_be_bytes());
        for px in out.chunks_exact_mut(4 * sample) {
            for (slot, value) in px.chunks_exact_mut(sample).zip(&wide) {
                slot.copy_from_slice(&value[..sample]);
            }
        }
    } else {
        if !layer.channels.iter().any(|c| c.id == -1) {
            blit(&mut out, doc.width, layer.rect, &[3], None, sample);
        }
        for channel in &layer.channels {
            let slots: &[usize] = match (channel.id, doc.grey) {
                (0, true) => &[0, 1, 2],
                (0, false) => &[0],
                (1, false) => &[1],
                (2, false) => &[2],
                (-1, _) => &[3],
                _ => continue,
            };
            let plane = read_plane(r, budget, channel, layer.rect, doc.depth)?;
            blit(&mut out, doc.width, layer.rect, slots, Some(&plane), sample);
        }
    }

    if let Some(mut mask) = layer.mask.filter(|m| !m.disabled) {
        if let Some(channel) = layer.channels.iter().find(|c| c.id == mask.channel) {
            let plane = if mask.rect.is_empty() {
                Vec::new()
            } else {
                read_plane(r, budget, channel, mask.rect, doc.depth)?
            };
            let plane = if mask.rendered {
                plane
            } else {
                soften(plane, &mut mask, sample, budget)?
            };
            apply_mask(&mut out, doc.width, &plane, mask, sample);
        }
    }
    Ok(out)
}

struct Overlap {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    skip_x: usize,
    skip_y: usize,
}

fn overlap(rect: Rect, canvas_w: usize, canvas_h: usize) -> Option<Overlap> {
    let clamp = |v: i32, hi: usize| {
        usize::try_from(i64::from(v).clamp(0, i64::try_from(hi).unwrap_or(0))).unwrap_or(0)
    };
    let (x0, x1) = (clamp(rect.left, canvas_w), clamp(rect.right, canvas_w));
    let (y0, y1) = (clamp(rect.top, canvas_h), clamp(rect.bottom, canvas_h));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let into = |edge: i32| usize::try_from(-i64::from(edge)).unwrap_or(0);
    Some(Overlap {
        x0,
        x1,
        y0,
        y1,
        skip_x: into(rect.left),
        skip_y: into(rect.top),
    })
}

fn blit(
    out: &mut [u8],
    width: u32,
    rect: Rect,
    slots: &[usize],
    plane: Option<&[u8]>,
    sample: usize,
) {
    let canvas_w = (width as usize).max(1);
    let Some(o) = overlap(rect, canvas_w, out.len() / (4 * sample) / canvas_w) else {
        return;
    };
    let plane_w = usize::try_from(rect.width()).unwrap_or(0);
    for y in o.y0..o.y1 {
        for x in o.x0..o.x1 {
            let value = match plane {
                Some(plane) => {
                    let at = ((y - o.y0 + o.skip_y) * plane_w + (x - o.x0 + o.skip_x)) * sample;
                    plane.get(at..at + sample).unwrap_or(&[0; 2][..sample])
                }
                None => &[255; 2][..sample],
            };
            let px = (y * canvas_w + x) * 4;
            for slot in slots {
                let at = (px + slot) * sample;
                if let Some(target) = out.get_mut(at..at + sample) {
                    target.copy_from_slice(value);
                }
            }
        }
    }
}

fn soften(
    plane: Vec<u8>,
    mask: &mut Mask,
    sample: usize,
    budget: &mut Budget,
) -> Result<Vec<u8>, MediaError> {
    let radius = if mask.rect.is_empty() {
        0
    } else {
        (mask.own.feather / 3f64.sqrt()).round() as i32
    };
    if mask.own.density == 255 && radius == 0 {
        return Ok(plane);
    }
    let full = if sample == 2 { 65535.0f32 } else { 255.0 };
    let density = f32::from(mask.own.density) / 255.0;
    let shown = |v: f32| full - (full - v) * density;
    let (from_w, grow) = (mask.rect.width() as usize, 3 * radius as usize);
    if grow > 0 {
        let edge = 3 * radius;
        mask.rect.left = mask.rect.left.saturating_sub(edge);
        mask.rect.top = mask.rect.top.saturating_sub(edge);
        mask.rect.right = mask.rect.right.saturating_add(edge);
        mask.rect.bottom = mask.rect.bottom.saturating_add(edge);
    }
    let (w, h) = (mask.rect.width(), mask.rect.height());
    budget.take_bytes(checked_raster_bytes(w, h, 2, 4)?)?;
    let (w, h) = (checked_usize(w)?, checked_usize(h)?);
    let outside = shown(f32::from(mask.default) / 255.0 * full);
    mask.default = (outside / full * 255.0).round() as u8;
    let mut now = vec![outside; w * h];
    for (i, value) in plane.chunks_exact(sample).enumerate() {
        let at = (i / from_w.max(1) + grow) * w + i % from_w.max(1) + grow;
        let value = match value {
            [hi, lo] => f32::from(u16::from_be_bytes([*hi, *lo])),
            _ => f32::from(value[0]),
        };
        if let Some(slot) = now.get_mut(at) {
            *slot = shown(value);
        }
    }
    if radius > 0 {
        let mut next = now.clone();
        for _ in 0..3 {
            box_blur(&now, &mut next, (h, w), (w, 1), radius, outside);
            box_blur(&next, &mut now, (w, h), (1, w), radius, outside);
        }
    }
    let encode = |v: &f32| (v.round() as u16).to_be_bytes();
    Ok(now
        .iter()
        .flat_map(|v| encode(v).into_iter().skip(2 - sample))
        .collect())
}

fn box_blur(
    from: &[f32],
    to: &mut [f32],
    (lines, len): (usize, usize),
    (line_step, step): (usize, usize),
    radius: i32,
    outside: f32,
) {
    let across = f64::from(2 * radius + 1);
    let radius = radius as isize;
    for line in 0..lines {
        let at = |i: isize| {
            let inside = usize::try_from(i).ok().filter(|i| *i < len);
            f64::from(inside.map_or(outside, |i| from[line * line_step + i * step]))
        };
        let mut sum: f64 = (-radius..=radius).map(at).sum();
        for i in 0..len {
            to[line * line_step + i * step] = (sum / across) as f32;
            let i = i as isize;
            sum += at(i + radius + 1) - at(i - radius);
        }
    }
}

fn apply_mask(out: &mut [u8], width: u32, plane: &[u8], mask: Mask, sample: usize) {
    let canvas_w = (width as usize).max(1);
    let inside = overlap(mask.rect, canvas_w, out.len() / (4 * sample) / canvas_w);
    let plane_w = usize::try_from(mask.rect.width()).unwrap_or(0);
    let default = [mask.default; 2];
    let default = &default[..sample];
    for (i, px) in out.chunks_exact_mut(4 * sample).enumerate() {
        let (x, y) = (i % canvas_w, i / canvas_w);
        let value = match &inside {
            Some(o) if (o.x0..o.x1).contains(&x) && (o.y0..o.y1).contains(&y) => {
                let at = ((y - o.y0 + o.skip_y) * plane_w + (x - o.x0 + o.skip_x)) * sample;
                plane.get(at..at + sample).unwrap_or(default)
            }
            _ => default,
        };
        fade(&mut px[3 * sample..], value);
    }
}

fn read_plane<R: Read + Seek>(
    r: &mut Reader<R>,
    budget: &mut Budget,
    channel: &Channel,
    rect: Rect,
    depth: u16,
) -> Result<Vec<u8>, MediaError> {
    let (width, height) = (rect.width(), rect.height());
    let sample = u64::from(depth / 8);
    let raw_len = checked_usize(checked_raster_bytes(width, height, 1, sample)?)?;
    let row = checked_usize(width * sample)?.max(1);
    let body = channel
        .len
        .checked_sub(2)
        .ok_or_else(|| bad("a channel is too short"))?;

    r.seek(channel.offset)?;
    Ok(match r.u16()? {
        0 => {
            if body < raw_len as u64 {
                return Err(bad("a channel is too short"));
            }
            r.bytes(raw_len, budget)?
        }
        1 => {
            let counts = r.bytes(checked_usize(height.saturating_mul(2))?, budget)?;
            let packed_len = body
                .checked_sub(counts.len() as u64)
                .ok_or_else(|| bad("a channel is too short"))?;
            let packed = r.bytes(checked_usize(packed_len)?, budget)?;
            if raw_len as u64 > packed_len.saturating_mul(64) {
                return Err(bad("a channel is too short"));
            }
            let mut out = budget.vec_with_capacity::<u8>(raw_len)?;
            out.resize(raw_len, 0);
            let mut at = 0usize;
            for (count, target) in counts.chunks_exact(2).zip(out.chunks_exact_mut(row)) {
                let count = usize::from(u16::from_be_bytes([count[0], count[1]]));
                budget.take_work(row as u64)?;
                unpack_bits(
                    packed.get(at..at.saturating_add(count)).unwrap_or(&[]),
                    target,
                );
                at = at.saturating_add(count);
            }
            out
        }
        kind @ (2 | 3) => {
            let packed = r.bytes(checked_usize(body)?, budget)?;
            budget.take_bytes(raw_len as u64)?;
            let mut out = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, raw_len)
                .map_err(|_| bad("a channel would not decompress"))?;
            if out.len() != raw_len {
                return Err(bad("a channel would not decompress"));
            }
            if kind == 3 {
                for line in out.chunks_exact_mut(row) {
                    if sample == 2 {
                        for x in (2..line.len().saturating_sub(1)).step_by(2) {
                            let sum = u16::from_be_bytes([line[x], line[x + 1]])
                                .wrapping_add(u16::from_be_bytes([line[x - 2], line[x - 1]]));
                            line[x..x + 2].copy_from_slice(&sum.to_be_bytes());
                        }
                    } else {
                        for x in 1..line.len() {
                            line[x] = line[x].wrapping_add(line[x - 1]);
                        }
                    }
                }
            }
            out
        }
        _ => return Err(bad("a channel uses a compression that is not read")),
    })
}

fn unpack_bits(source: &[u8], target: &mut [u8]) {
    let (mut from, mut to) = (0usize, 0usize);
    while to < target.len() {
        let Some(&head) = source.get(from) else {
            return;
        };
        from += 1;
        let room = target.len() - to;
        if head < 128 {
            let run = usize::from(head) + 1;
            let Some(bytes) = source.get(from..from + run) else {
                return;
            };
            let run = run.min(room);
            target[to..to + run].copy_from_slice(&bytes[..run]);
            from += usize::from(head) + 1;
            to += run;
        } else if head != 128 {
            let Some(&byte) = source.get(from) else {
                return;
            };
            from += 1;
            let run = (257 - usize::from(head)).min(room);
            target[to..to + run].fill(byte);
            to += run;
        }
    }
}
