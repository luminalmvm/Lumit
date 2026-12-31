use super::{BridgeCaptionsOut, BridgeExportAlso, BridgeExportLoudness, BridgeExportSpec};
use crate::api::{composition::CompositionReference, BridgeError};
use crate::export::list;
use flutter_rust_bridge::frb;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BridgeExportFile {
    pub name: String,
    pub spec: BridgeExportSpec,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BridgeExportList {
    pub files: Vec<BridgeExportFile>,
    pub folder: String,
    pub span: String,
    pub over: bool,
    #[serde(default)]
    pub trimmed: i64,
    #[serde(default)]
    pub frames: i64,
}

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeExportName {
    pub folder: String,
    pub name: String,
    pub words: Vec<(String, String)>,
    pub after: String,
    pub codec: String,
    pub captions: BridgeCaptionsOut,
    pub stems: Vec<String>,
    pub over: bool,
    pub landed: String,
}

#[frb(sync)]
pub fn export_failure_cause(error: String) -> String {
    lumit_render::export::cause::cause(&error)
}

#[frb(sync)]
pub fn export_name_filled(name: String, words: Vec<(String, String)>) -> String {
    crate::export::names::filled(&name, &words)
}

pub fn export_names(files: Vec<BridgeExportName>) -> Vec<String> {
    list::names(&files)
}

#[frb(sync)]
pub fn export_spec_shared(from: BridgeExportSpec, onto: BridgeExportSpec) -> BridgeExportSpec {
    list::shared(&from, onto)
}

#[frb(sync)]
pub fn export_spec_elsewhere(
    spec: BridgeExportSpec,
    width: Option<u32>,
    height: Option<u32>,
    loudness: Option<BridgeExportLoudness>,
) -> BridgeExportSpec {
    BridgeExportSpec {
        width: width.unwrap_or(spec.width),
        height: height.unwrap_or(spec.height),
        crop_top: 0,
        crop_left: 0,
        crop_bottom: 0,
        crop_right: 0,
        use_region_of_interest: false,
        region: Vec::new(),
        loudness,
        ..spec
    }
}

#[frb(sync)]
pub fn export_spec_fitted(
    spec: BridgeExportSpec,
    was: BridgeExportSpec,
    now: BridgeExportSpec,
) -> BridgeExportSpec {
    list::fitted(spec, &was, &now)
}

#[frb(sync)]
pub fn export_spec_job(
    spec: BridgeExportSpec,
    also: Vec<BridgeExportAlso>,
    make_a_noise: bool,
    open_folder: bool,
) -> BridgeExportSpec {
    BridgeExportSpec {
        also,
        make_a_noise,
        open_folder,
        ..spec
    }
}

#[frb(sync)]
pub fn export_spec_captions(spec: BridgeExportSpec) -> Option<BridgeExportSpec> {
    list::captions_beside(spec)
}

#[frb(sync)]
pub fn export_spec_rows(spec: BridgeExportSpec) -> Vec<BridgeExportFile> {
    list::rows(spec)
}

impl CompositionReference {
    #[frb(sync)]
    pub fn export_from_one_render(
        &self,
        lead: BridgeExportSpec,
        others: Vec<BridgeExportSpec>,
    ) -> Result<Vec<bool>, BridgeError> {
        let settings = self.get_settings()?;
        let size = (settings.width, settings.height);
        Ok(others
            .iter()
            .map(|other| list::from_one_render(&lead, other, size))
            .collect())
    }

    #[frb(sync)]
    pub fn export_untaken(
        &self,
        spec: BridgeExportSpec,
        path: String,
    ) -> Result<String, BridgeError> {
        let comp = self.composition()?;
        Ok(crate::export::taken::untaken_by(&comp, &spec, &path))
    }

    #[frb(sync)]
    pub fn export_last(&self) -> Option<BridgeExportList> {
        list::last(self.id)
    }

    pub fn keep_export_list(&self, list: BridgeExportList) {
        list::keep(self.id, list);
    }
}
