use flutter_rust_bridge::frb;
use lumit_render::export_defaults::{ExportDefaults, Start};
use lumit_render::export_presets::PresetLibrary;

use super::BridgeExportSpec;
use crate::api::colour::with_colour;
use crate::api::{composition::CompositionReference, BridgeError};
use crate::export::opens::{change_stored, silent, stored, used, Opens};

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeExportOpening {
    pub spec: BridgeExportSpec,
    pub base: String,
    pub resolution: u32,
}

impl CompositionReference {
    fn opens<T>(&self, read: impl FnOnce(Opens) -> T) -> Result<T, BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        with_colour(&state, |colour| {
            read(Opens {
                library: PresetLibrary::load_default(),
                comp: Some(comp),
                colour: Some(colour),
                silent: &|| silent(&doc, comp),
            })
        })
    }

    #[frb(sync)]
    pub fn export_opening(&self) -> Option<BridgeExportOpening> {
        self.opens(|opens| opens.settings(&stored(&opens.library)))
            .ok()?
    }

    #[frb(sync)]
    pub fn export_is_default(&self, opening: BridgeExportOpening) -> bool {
        self.opens(|opens| {
            let chosen = stored(&opens.library).chosen;
            let now = opens.comp.map(|comp| used(&opens.library, &opening, comp));
            chosen.is_set() && now == Some(Ok(chosen))
        })
        .unwrap_or_default()
    }

    #[frb(sync)]
    pub fn export_is_preset(&self, opening: BridgeExportOpening) -> bool {
        let Ok(doc) = self.document() else {
            return false;
        };
        doc.comp(self.id).is_some_and(|comp| {
            used(&PresetLibrary::load_default(), &opening, comp)
                .is_ok_and(|now| now == Start::preset(&opening.base))
        })
    }

    pub fn export_remember(
        &self,
        opening: BridgeExportOpening,
        as_default: bool,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        change_stored(|library, kept| {
            let start = used(library, &opening, comp)?;
            match as_default {
                true => kept.chosen = start,
                false => kept.last = start,
            }
            Ok(())
        })
        .map_err(BridgeError::ExportFailed)
    }
}

pub fn export_settings_refresh() {
    PresetLibrary::refresh_default();
    ExportDefaults::refresh_default();
}

#[frb(sync)]
pub fn export_preset_to_open_on(comp: Option<CompositionReference>) -> String {
    let first = |opens: Opens| opens.preset(&stored(&opens.library));
    let found = match comp {
        Some(comp) => comp.opens(first).ok().flatten(),
        None => first(Opens {
            library: PresetLibrary::load_default(),
            comp: None,
            colour: None,
            silent: &|| false,
        }),
    };
    found.unwrap_or_default()
}
