use crate::export::{AlphaMode, Channels, ExportSpec};
use lumit_core::model::FootageItem;
use lumit_media::encode::Metadata;
use lumit_project::alpha_record::{mode, read_record, record, PRE, STRAIGHT};
use std::path::Path;

const ORIGIN: &str = "lumit_linear_alpha";

fn tag(spec: &ExportSpec) -> Option<&'static str> {
    (spec.channels == Channels::RgbAlpha && spec.format.caps().alpha_mode).then_some(
        match spec.alpha {
            AlphaMode::Premultiplied => PRE,
            AlphaMode::Straight => STRAIGHT,
        },
    )
}

pub(crate) fn metadata(spec: &ExportSpec) -> Metadata {
    let mut metadata = spec.metadata.clone();
    metadata.remove(lumit_media::encode::ALPHA_TAG);
    if let Some(mode) = tag(spec) {
        metadata.set(lumit_media::encode::ALPHA_TAG, mode);
    }
    metadata
}

pub(crate) fn detected(
    path: &Path,
    fp: Option<&lumit_core::model::Fingerprint>,
) -> Option<AlphaMode> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let value = match ext.as_str() {
        "mov" | "webm" => lumit_media::probe::export_alpha_tag(path)?,
        "png" | "tif" | "tiff" | "exr" => {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(mode) = lumit_media::encode::image_alpha::read(path) {
                use lumit_media::encode::image_alpha::ImageAlpha;
                return Some(match mode {
                    ImageAlpha::Straight => AlphaMode::Straight,
                    ImageAlpha::Premultiplied => AlphaMode::Premultiplied,
                });
            }
            let text = read_record(&record(path)?)?;
            mode(&text, fp?)?.to_owned()
        }
        _ => return None,
    };
    match value.as_str() {
        PRE => Some(AlphaMode::Premultiplied),
        STRAIGHT => Some(AlphaMode::Straight),
        _ => None,
    }
}

pub fn on_import(item: &mut FootageItem) {
    let path = Path::new(&item.media.absolute_path);
    if detected(path, item.media.fingerprint.as_ref()) == Some(AlphaMode::Premultiplied) {
        item.interpretation.alpha =
            lumit_core::interpretation::AlphaMode::Premultiplied { matte: [0; 3] };
        item.media.extra.insert(ORIGIN.into(), true.into());
    }
}

pub(crate) fn associated(item: &FootageItem) -> bool {
    item.media.extra.get(ORIGIN).and_then(|v| v.as_bool()) == Some(true)
}
