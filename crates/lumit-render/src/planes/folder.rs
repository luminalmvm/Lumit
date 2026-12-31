use super::{PlaneKey, PlaneKind, PlaneOut};
use lumit_core::planes::PlaneTask;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

const MADE_FOR: &str = "Lumit analysis";

type Png = png::Reader<BufReader<File>>;

pub(super) struct Folder<'a> {
    dir: &'a Path,
    name: Option<String>,
    rendered: bool,
}

fn made_for(reader: &Png) -> Option<&str> {
    let texts = &reader.info().uncompressed_latin1_text;
    let ours = texts.iter().find(|t| t.keyword == MADE_FOR)?;
    Some(&ours.text)
}

/// Where frame `frame` of a plane of `kind` is written in `dir`. Numbered by
/// the source frame, so a span moved along the shot lands beside what an
/// earlier one wrote rather than over it.
pub(super) fn png_path(dir: &Path, kind: PlaneKind, frame: i64) -> PathBuf {
    let name = match kind {
        PlaneKind::Depth => "depth",
        PlaneKind::Matte => "matte",
    };
    dir.join(format!("{name}_{frame:06}.png"))
}

impl<'a> Folder<'a> {
    pub(super) fn new(dir: &'a Path, key: Option<PlaneKey>) -> Self {
        Folder {
            dir,
            name: key.map(|k| k.file_name()),
            rendered: key.is_some_and(|k| k.rendered.is_some()),
        }
    }

    fn open(&self, kind: PlaneKind, frame: i64) -> Option<Png> {
        let file = File::open(png_path(self.dir, kind, frame)).ok()?;
        png::Decoder::new(BufReader::new(file)).read_info().ok()
    }

    pub(super) fn holds(&self, kind: PlaneKind, frame: i64) -> bool {
        self.open(kind, frame)
            .is_some_and(|png| made_for(&png).is_none_or(|name| Some(name) == self.name.as_deref()))
    }

    /// Write one plane as a greyscale PNG: sixteen bits for depth, eight for a
    /// matte, at the model's own raster. A folder that cannot be written is
    /// skipped quietly, since the cache still holds every plane.
    pub(super) fn write(&self, out: &PlaneOut, frame: i64) {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, out.width, out.height);
        encoder.set_color(png::ColorType::Grayscale);
        if let Some(name) = &self.name {
            let _ = encoder.add_text_chunk(MADE_FOR.into(), name.clone());
        }
        let data = match out.kind {
            // PNG keeps sixteen-bit samples big-endian and a plane keeps them
            // little-endian.
            PlaneKind::Depth => {
                encoder.set_depth(png::BitDepth::Sixteen);
                out.data
                    .chunks_exact(2)
                    .flat_map(|p| [p[1], p[0]])
                    .collect()
            }
            PlaneKind::Matte => {
                encoder.set_depth(png::BitDepth::Eight);
                out.data.clone()
            }
        };
        let written = encoder.write_header().and_then(|mut writer| {
            writer
                .write_image_data(&data)
                .and_then(|()| writer.finish())
        });
        if written.is_ok() && std::fs::create_dir_all(self.dir).is_ok() {
            let _ = std::fs::write(png_path(self.dir, out.kind, frame), bytes);
        }
    }

    /// Frame `frame`'s plane out of the folder, or `None` when it is not there,
    /// was made for other footage or settings, or has the wrong depth or colour
    /// type. A comp may have changed since, so its own are never read back.
    pub(super) fn read(&self, task: PlaneTask, frame: i64) -> Option<PlaneOut> {
        let (kind, depth) = match task {
            PlaneTask::Depth => (PlaneKind::Depth, png::BitDepth::Sixteen),
            PlaneTask::Matte => (PlaneKind::Matte, png::BitDepth::Eight),
        };
        let mut reader = self.open(kind, frame)?;
        if made_for(&reader).is_some_and(|name| self.rendered || Some(name) != self.name.as_deref())
        {
            return None;
        }
        let mut data = vec![0u8; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut data).ok()?;
        if info.color_type != png::ColorType::Grayscale || info.bit_depth != depth {
            return None;
        }
        data.truncate(info.buffer_size());
        if kind == PlaneKind::Depth {
            data.chunks_exact_mut(2).for_each(|p| p.swap(0, 1));
        }
        Some(PlaneOut {
            width: info.width,
            height: info.height,
            kind,
            data,
        })
    }
}
