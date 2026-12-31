use super::{changed, drain, facts, pump, slot, versioned, Item, ItemState, Source};
use crate::api::composition::{ranges::clock_of, BridgeCompClock};
use crate::export::{frame_file, taken, to_export_spec};
use lumit_core::pixels::{fit_contain, resize_into, Resample};
use lumit_render::export::{Channels, Crop, ExportSpec};
use lumit_render::retained::ExportAnalyses;
use std::path::{Path, PathBuf};

type Picture = (Vec<u8>, u32, u32);

pub(crate) fn files(id: u32) -> Vec<String> {
    let (written, frames) = {
        let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        let Some(item) = guard.queue.iter().find(|item| item.id == id) else {
            return Vec::new();
        };
        let mut written = vec![(item.out_path.clone(), item.spec.codec.clone())];
        written.extend(crate::export::also::paths(&item.out_path, &item.spec.also));
        (written, item.facts.frames as usize)
    };
    written
        .iter()
        .flat_map(|(path, codec)| {
            if codec.ends_with("_stems") {
                return taken::beside(Path::new(path), " - ");
            }
            let numbered = frame_file(path, codec, 1) != frame_file(path, codec, 2);
            let last = if numbered { frames.max(1) } else { 1 };
            (1..=last).map(|n| frame_file(path, codec, n)).collect()
        })
        .filter(|file| lumit_media::exists(file))
        .map(|file| file.to_string_lossy().into_owned())
        .collect()
}

pub(super) fn clock(item: &Item) -> Option<BridgeCompClock> {
    match &item.source {
        Source::Document(doc) => doc.comp(item.comp).map(clock_of),
        Source::Job { .. } | Source::Finished => None,
    }
}

pub(crate) fn to_be_written(except: Option<u32>) -> Vec<String> {
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    drain(&mut guard);
    pump(&mut guard);
    let waiting = guard.queue.iter().filter(|item| {
        Some(item.id) != except && matches!(item.state, ItemState::Waiting | ItemState::Running)
    });
    waiting
        .flat_map(|item| {
            let comp = match &item.source {
                Source::Document(doc) => doc.comp(item.comp),
                _ => None,
            };
            let stems = comp.map(|comp| taken::stems_of(comp, &item.spec));
            let writes = taken::Writes {
                codec: &item.spec.codec,
                captions: item.spec.captions,
                also: &item.spec.also,
                stems: &stems.unwrap_or_default(),
            };
            writes.files(&item.out_path)
        })
        .collect()
}

pub(crate) fn picture(id: u32, edge: u32) -> Option<Picture> {
    let (source, version, comp, spec, path, done, frames) = {
        let guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        let item = guard.queue.iter().find(|item| item.id == id)?;
        let source = match &item.source {
            Source::Document(doc) => Some(doc.clone()),
            Source::Finished => None,
            Source::Job { .. } => return None,
        };
        let done = matches!(item.state, ItemState::Done { .. });
        (
            source,
            item.version.clone(),
            item.comp,
            item.spec.clone(),
            item.out_path.clone(),
            done,
            item.facts.frames,
        )
    };
    if done {
        let first = frame_file(&path, &spec.codec, 1);
        let middle = frame_file(&path, &spec.codec, frames as usize / 2 + 1);
        let at = if first == middle { frames / 2 } else { 0 };
        return decoded(middle, edge, at);
    }
    let doc = versioned(&source?, &version).ok()?;
    let scene = doc.comp(comp)?;
    let spec = to_export_spec(&spec, scene.width, scene.height).ok()?;
    if !spec.format.caps().video {
        return None;
    }
    let (start, end) = lumit_render::export::frame_span(scene, &spec);
    let whole = (scene.width, scene.height);
    let (kept, size) = shape(&spec, whole);
    let (wide, high) = kept.output_size(whole.0, whole.1);
    let scale = f64::from(edge.max(1)) / f64::from(wide.max(high).max(1));
    let scale = scale.clamp(1e-4, 1.0) as f32;
    let drawn = crate::render::thumbnail(&doc, comp, ((start + end) / 2) as u64, scale)?;
    if kept == Crop::NONE && size == whole {
        return Some(drawn);
    }
    Some(framed(drawn, &spec, whole, edge))
}

fn shape(spec: &ExportSpec, whole: (u32, u32)) -> (Crop, (u32, u32)) {
    let size = match spec.target {
        Some(size) if size != whole => size,
        _ => spec.crop.output_size(whole.0, whole.1),
    };
    if spec.fill {
        (spec.crop.filling(whole, size), size)
    } else {
        (spec.crop, size)
    }
}

fn framed((px, w, h): Picture, spec: &ExportSpec, whole: (u32, u32), edge: u32) -> Picture {
    let (kept, size) = shape(spec, whole);
    let to = |of: u32, by: u32, over: u32| {
        (f64::from(of) * f64::from(by) / f64::from(over.max(1))).round() as u32
    };
    let crop = Crop {
        top: to(kept.top, h, whole.1),
        left: to(kept.left, w, whole.0),
        bottom: to(kept.bottom, h, whole.1),
        right: to(kept.right, w, whole.0),
    };
    let (wide, high, _, _) = fit_contain(size.0, size.1, edge, edge);
    let at = if spec.fill {
        (wide, high, 0, 0)
    } else {
        let (kept_w, kept_h) = kept.output_size(whole.0, whole.1);
        fit_contain(kept_w, kept_h, wide, high)
    };
    let cut = crop.apply(px, w, h, 4);
    let mut out = resize_into(
        &cut,
        crop.output_size(w, h),
        (wide, high),
        at,
        Resample::High,
    );
    if spec.channels != Channels::RgbAlpha {
        out.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
    }
    (out, wide, high)
}

#[cfg(feature = "media")]
fn decoded(file: PathBuf, edge: u32, at: u64) -> Option<Picture> {
    let source = lumit_media::sequence::MediaSource::file(file);
    crate::media::thumb_decode(&source, edge, i64::try_from(at).ok()?)
        .map(|(width, height, rgba)| (rgba, width, height))
}

#[cfg(not(feature = "media"))]
fn decoded(_file: PathBuf, _edge: u32, _at: u64) -> Option<Picture> {
    None
}

pub(crate) fn again(id: u32) -> Option<u32> {
    let kept_doc = {
        let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
        drain(&mut guard);
        let item = guard.queue.iter().find(|item| item.id == id)?;
        match &item.source {
            Source::Document(doc) => Ok(doc.clone()),
            Source::Finished => Err((item.facts.clone(), item.comp)),
            Source::Job { .. } => return None,
        }
    };
    let doc = match kept_doc {
        Ok(doc) => doc,
        Err((facts, comp)) => facts::current(&facts, comp)
            .filter(|doc| lumit_render::decode::addon_needs(doc).is_empty())?,
    };
    let open = crate::closing::is_open;
    let kept = (!open(doc.id)).then(|| ExportAnalyses::on_disk(open));
    let mut guard = slot().lock().unwrap_or_else(|p| p.into_inner());
    let at = guard.queue.iter().position(|item| item.id == id)?;
    let new = guard.next_id;
    guard.next_id += 1;
    let was = &guard.queue[at];
    let again = Item {
        id: new,
        comp_name: was.comp_name.clone(),
        kept,
        source: Source::Document(doc),
        comp: was.comp,
        spec: was.spec.clone(),
        out_path: was.out_path.clone(),
        state: ItemState::Waiting,
        paused: false,
        started: None,
        armed: false,
        version: was.version.clone(),
        group: was.group,
        relinks: was.relinks.clone(),
        facts: facts::Facts::default(),
        left: None,
        tries: Default::default(),
        fault: None,
    };
    changed();
    guard.queue.insert(at + 1, again);
    Some(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_row_shows_the_shape_of_its_own_file() {
        let whole = (1920, 1080);
        let drawn = || (vec![200u8; 160 * 90 * 4], 160, 90);
        let at = |(px, w, _): &Picture, x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 3]]
        };
        let mut spec = ExportSpec {
            target: Some((1080, 1920)),
            ..ExportSpec::default()
        };
        let bars = framed(drawn(), &spec, whole, 160);
        assert_eq!((bars.1, bars.2), (90, 160));
        assert_eq!(at(&bars, 45, 2), [0, 255]);
        assert_eq!(at(&bars, 45, 80), [200, 255]);
        spec.fill = true;
        let full = framed(drawn(), &spec, whole, 160);
        assert_eq!((full.1, full.2), (90, 160));
        assert_eq!(at(&full, 45, 2), [200, 255]);
        spec = ExportSpec {
            crop: Crop {
                left: 960,
                ..Crop::NONE
            },
            ..ExportSpec::default()
        };
        let half = framed(drawn(), &spec, whole, 160);
        assert_eq!((half.1, half.2), (142, 160));
        assert!(half.0.chunks_exact(4).all(|pixel| pixel[0] == 200));
    }
}
