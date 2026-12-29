use flutter_rust_bridge::frb;
use lumit_render::export_presets::PresetLibrary;
use lumit_render::headless::AudioJobsBuilder;

use super::BridgeExportSpec;
use crate::api::colour::with_colour;
use crate::api::{composition::CompositionReference, BridgeError};
use crate::export::opens::{stored, used, Opens};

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
        let silent = || {
            let mut sound = AudioJobsBuilder::new();
            !comp.layers.iter().any(|l| sound.layer_has_audio(&doc, l))
        };
        let state = self.project()?;
        let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
        with_colour(&state, |colour| {
            read(Opens {
                library: PresetLibrary::load_default(),
                comp: Some(comp),
                colour: Some(colour),
                silent: &silent,
            })
        })
    }

    #[frb(sync)]
    pub fn export_opening(&self) -> Option<BridgeExportOpening> {
        self.opens(|opens| opens.settings(&stored(&opens.library)))
            .ok()?
    }

    #[frb(sync)]
    pub fn export_remember(
        &self,
        opening: BridgeExportOpening,
        as_default: bool,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let library = PresetLibrary::load_default();
        let mut kept = stored(&library);
        let start = used(&library, &opening, comp).map_err(BridgeError::ExportFailed)?;
        match as_default {
            true => kept.chosen = start,
            false => kept.last = start,
        }
        kept.save_default().map_err(BridgeError::ExportFailed)
    }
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
