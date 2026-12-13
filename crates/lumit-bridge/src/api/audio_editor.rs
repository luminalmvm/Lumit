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

impl LayerReference {
    pub fn open_audio_plugin_editor(
        &self,
        effect: Uuid,
        clip: Option<Uuid>,
        frame: i64,
        owner: i64,
    ) -> Result<AudioPluginEditor, BridgeError> {
        #[cfg(windows)]
        return windows::Editor::open(self, effect, clip, frame, owner as u64).map(|inner| AudioPluginEditor { inner });
        #[cfg(not(windows))]
        {
            let _ = (effect, clip, frame, owner);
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

    pub fn poll(&self, close: bool) -> Result<bool, BridgeError> {
        #[cfg(windows)]
        return self.inner.poll(close);
        #[cfg(not(windows))]
        {
            let _ = close;
            Ok(false)
        }
    }

    #[frb(sync)]
    pub fn apply(&self, frame: i64) -> Result<bool, BridgeError> {
        #[cfg(windows)]
        return self.inner.apply(frame);
        #[cfg(not(windows))]
        {
            let _ = frame;
            Ok(false)
        }
    }
}
