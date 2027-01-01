use crate::api::export::BridgeExportAlso;

#[cfg(feature = "media")]
pub(super) fn to_engine(
    also: &[BridgeExportAlso],
    (width, height): (u32, u32),
) -> Result<Vec<lumit_render::export::outputs::AlsoWrite>, String> {
    also.iter()
        .map(|a| {
            let own = |spec| super::to_export_spec(spec, width, height);
            Ok(lumit_render::export::outputs::AlsoWrite {
                format: super::export_format(&a.codec)?,
                suffix: a.suffix.clone(),
                own: a.spec.as_ref().map(own).transpose()?,
            })
        })
        .collect()
}

#[cfg(feature = "media")]
pub(super) fn from_engine(
    also: &[lumit_render::export::outputs::AlsoWrite],
) -> Vec<BridgeExportAlso> {
    also.iter()
        .map(|a| BridgeExportAlso {
            codec: super::format_key(a.format),
            suffix: a.suffix.clone(),
            spec: a.own.as_ref().and_then(super::from_export_spec),
        })
        .collect()
}

pub(super) fn bytes(out_path: &str, also: &[BridgeExportAlso]) -> u64 {
    paths(out_path, also)
        .into_iter()
        .map(|(path, _)| path)
        .chain(std::iter::once(out_path.to_owned()))
        .filter(|path| lumit_core::connections::allowed(path))
        .map(|path| std::fs::metadata(path).map_or(0, |m| m.len()))
        .sum()
}

/// Where each extra file of an export to `out_path` is written, with its
/// format key. A key this build cannot write has no file.
pub(crate) fn paths(out_path: &str, also: &[BridgeExportAlso]) -> Vec<(String, String)> {
    #[cfg(feature = "media")]
    {
        also.iter()
            .filter_map(|a| {
                let extra = lumit_render::export::outputs::AlsoWrite {
                    format: super::export_format(&a.codec).ok()?,
                    suffix: a.suffix.clone(),
                    own: None,
                };
                let path =
                    lumit_render::export::outputs::path_for(std::path::Path::new(out_path), &extra);
                Some((path.to_string_lossy().into_owned(), a.codec.clone()))
            })
            .collect()
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = (out_path, also);
        Vec::new()
    }
}
