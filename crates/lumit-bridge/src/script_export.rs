use lumit_core::model::Composition;
use lumit_render::export::ExportSpec;
use lumit_render::export_presets::PresetLibrary;
use lumit_script::{ExportOptions, ScriptError};
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
use crate::api::export::BridgeExportSpec;

fn decode(value: Value) -> Result<ExportSpec, String> {
    let fields = value
        .as_object()
        .ok_or("Export settings are a JSON object.")?;
    let known = serde_json::to_value(ExportSpec::default()).map_err(|e| e.to_string())?;
    if let Some(key) = fields.keys().find(|key| known.get(key.as_str()).is_none()) {
        return Err(format!("There is no export setting called {key}."));
    }
    let alpha_given = fields.contains_key("alpha");
    let mut spec: ExportSpec = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if !alpha_given {
        spec.alpha = spec.format.usual_alpha();
    }
    if spec
        .range
        .is_some_and(|(a, b)| a >= b || i64::try_from(b).is_err())
    {
        return Err("The export range needs a start and a later end.".into());
    }
    Ok(spec)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read(path: &std::path::Path) -> Result<BridgeExportSpec, String> {
    let text = lumit_ingress::read_to_string_capped(path, crate::script::MAX_SOURCE_BYTES)
        .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let spec =
        decode(serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?)?;
    crate::export::from_export_spec(&spec)
        .ok_or_else(|| "This build of Lumit cannot export.".into())
}

pub(crate) fn settings(
    options: ExportOptions,
    comp: Option<&Composition>,
    out: Option<&std::path::Path>,
) -> Result<ExportSpec, ScriptError> {
    let mut spec = match (options.preset, options.spec) {
        (Some(_), Some(_)) => {
            return Err(ScriptError::BadArgs(
                "Give a preset or export settings, one at a time.".into(),
            ))
        }
        (Some(name), None) => PresetLibrary::load_default()
            .get(&name, comp)
            .ok_or_else(|| {
                ScriptError::NotFound(format!("There is no export preset called {name}."))
            })?,
        (None, Some(value)) => decode(value).map_err(ScriptError::BadArgs)?,
        (None, None) => ExportSpec::default(),
    };
    if let Some([first, last]) = options.range {
        if first > last || last >= i64::MAX as usize {
            return Err(ScriptError::BadArgs(
                "Give the first and last frames in order.".into(),
            ));
        }
        spec.range = Some((first, last + 1));
    }
    if let Some(out) = out {
        spec.format = spec.format.in_file(out);
        spec.audio_depth = spec.format.sound_depth(spec.audio_depth);
    }
    Ok(spec)
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
pub(crate) fn frame(
    doc: std::sync::Arc<lumit_core::model::Document>,
    comp: uuid::Uuid,
    frame: u64,
    out: &std::path::Path,
    options: lumit_script::FrameOptions,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(u32, u32), ScriptError> {
    use lumit_media::encode::{sequence_frame_path, BitDepth, ImageFormat};
    use lumit_render::export::{self, format::ExportFormat, Channels, ColourSpace, ExportEvent};
    use lumit_script::FrameFormat;
    use std::sync::mpsc::RecvTimeoutError;
    if !options.overwrite && out.symlink_metadata().is_ok() {
        return Err(ScriptError::BadArgs(format!(
            "{} is already there.",
            out.display()
        )));
    }
    export::own_footage::refuse(&doc, comp, &[], [out]).map_err(ScriptError::Failed)?;
    let (format, depth) = match options.format {
        FrameFormat::Png => (ImageFormat::Png, BitDepth::Eight),
        FrameFormat::Png16 => (ImageFormat::Png, BitDepth::Sixteen),
        FrameFormat::Exr => (ImageFormat::Exr, BitDepth::Half),
    };
    let colour_space = match (format, options.colour_space.as_deref()) {
        (ImageFormat::Exr, None | Some("linear")) => ColourSpace::default(),
        (ImageFormat::Exr, _) => {
            return Err(ScriptError::BadArgs(
                "OpenEXR frames are scene-linear.".into(),
            ))
        }
        (_, None | Some("srgb")) => ColourSpace::SrgbRec709,
        (_, Some(name)) => ColourSpace::from_stored_name(name),
    };
    let c = doc
        .comp(comp)
        .ok_or_else(|| ScriptError::NotFound("The comp has gone.".into()))?;
    let scaled = |n: u32| (f64::from(n) * f64::from(options.scale)).round().max(1.0) as u32;
    let size = (scaled(c.width), scaled(c.height));
    let index = usize::try_from(frame)
        .ok()
        .filter(|i| *i < usize::MAX)
        .ok_or_else(|| ScriptError::BadArgs("That frame is out of range.".into()))?;
    let spec = ExportSpec {
        format: ExportFormat::Images(format),
        depth,
        colour_space,
        channels: Channels::Rgb,
        include_audio: false,
        target: Some(size),
        range: Some((index, index + 1)),
        ..ExportSpec::default()
    };
    let temporary = out.with_file_name(format!(".{}.{}", uuid::Uuid::now_v7(), format.extension()));
    let file = sequence_frame_path(&temporary, 1);
    crate::framecache::governor::publish_machine();
    let handle = export::start(doc, comp, Vec::new(), temporary, spec);
    loop {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            handle.cancel();
        }
        match handle
            .events
            .recv_timeout(std::time::Duration::from_millis(100))
        {
            Ok(ExportEvent::Done(_)) => break,
            Ok(ExportEvent::Failed(why)) => return Err(ScriptError::Failed(why)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(ScriptError::Failed("The frame export stopped.".into()))
            }
            _ => {}
        }
    }
    let written = if options.overwrite {
        std::fs::rename(&file, out)
    } else {
        std::fs::hard_link(&file, out)
    };
    if !options.overwrite || written.is_err() {
        let _ = std::fs::remove_file(file);
    }
    written.map_err(|e| {
        ScriptError::Failed(format!("{} could not be written: {e}.", out.display()))
    })?;
    Ok(size)
}

pub(crate) fn save(name: &str, value: Value) -> Result<(), ScriptError> {
    let spec = decode(value).map_err(ScriptError::BadArgs)?;
    spec.check().map_err(ScriptError::BadArgs)?;
    let mut added = false;
    let saved = PresetLibrary::change_default(|library| {
        if library.get(name.trim(), None).is_some() {
            return Err("That preset name is already taken.".into());
        }
        library.put(name, spec)?;
        added = true;
        Ok(())
    });
    saved.map_err(match added {
        true => ScriptError::Failed,
        false => ScriptError::BadArgs,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_render::export::AlphaMode;

    #[test]
    fn alpha_left_unsaid_is_what_the_format_is_read_as() {
        let alpha = |spec: Value| decode(spec).unwrap().alpha;
        let vp9 = serde_json::json!({"format": {"Video": "Vp9"}});
        assert_eq!(alpha(vp9), AlphaMode::Straight);
        let exr = serde_json::json!({"format": {"Images": "Exr"}});
        assert_eq!(alpha(exr), AlphaMode::Premultiplied);
        let said = serde_json::json!({"format": {"Video": "Vp9"}, "alpha": "Premultiplied"});
        assert_eq!(alpha(said), AlphaMode::Premultiplied);
    }
}
