use crate::api::layer::LayerReference;
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use uuid::Uuid;

#[cfg(windows)]
mod windows;

#[frb(opaque)]
pub struct AudioPluginEditor {
    #[cfg(windows)]
    inner: windows::Editor,
}

#[frb(non_opaque)]
pub struct BridgeAudioEditorChrome {
    pub surface: u32,
    pub text: u32,
    pub border: u32,
    pub pressed: u32,
    pub close_label: String,
}

impl LayerReference {
    pub fn open_audio_plugin_editor(
        &self,
        effect: Uuid,
        clip: Option<Uuid>,
        frame: i64,
        owner: i64,
        chrome: Option<BridgeAudioEditorChrome>,
    ) -> Result<AudioPluginEditor, BridgeError> {
        #[cfg(windows)]
        return windows::Editor::open(self, effect, clip, frame, owner as u64, chrome)
            .map(|inner| AudioPluginEditor { inner });
        #[cfg(not(windows))]
        {
            let _ = (effect, clip, frame, owner, chrome);
            Err(BridgeError::InvalidEffect)
        }
    }
}

impl AudioPluginEditor {
    pub fn raise_window(&self) -> Result<(), BridgeError> {
        #[cfg(windows)]
        return self.inner.show();
        #[cfg(not(windows))]
        Err(BridgeError::InvalidEffect)
    }

    pub fn poll(&self, close: bool, frame: i64) -> Result<BridgeEditorPoll, BridgeError> {
        #[cfg(windows)]
        return self.inner.poll(close, frame);
        #[cfg(not(windows))]
        {
            let _ = (close, frame);
            Ok(BridgeEditorPoll::default())
        }
    }
}

#[frb(non_opaque)]
#[derive(Default)]
pub struct BridgeEditorPoll {
    pub visible: bool,
    pub changed: bool,
}
