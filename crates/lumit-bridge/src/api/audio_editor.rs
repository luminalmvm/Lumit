use crate::api::layer::LayerReference;
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use uuid::Uuid;

#[cfg(not(target_arch = "wasm32"))]
mod session;

#[frb(opaque)]
pub struct AudioPluginEditor {
    #[cfg(not(target_arch = "wasm32"))]
    inner: session::Editor,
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
        #[cfg(not(target_arch = "wasm32"))]
        return session::Editor::open(self, effect, clip, frame, owner as u64, chrome)
            .map(|inner| AudioPluginEditor { inner });
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (effect, clip, frame, owner, chrome);
            Err(BridgeError::InvalidEffect)
        }
    }
}

impl AudioPluginEditor {
    pub fn changes(&self, sink: crate::frb_generated::StreamSink<bool>) -> Result<(), BridgeError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let send = std::sync::Arc::new(move |connected: bool| {
                let _ = sink.add(connected);
            });
            self.inner.watch(send.clone())?;
            send(true);
            Ok(())
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = sink;
            Err(BridgeError::InvalidEffect)
        }
    }

    pub fn raise_window(&self) -> Result<(), BridgeError> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.inner.show();
        #[cfg(target_arch = "wasm32")]
        Err(BridgeError::InvalidEffect)
    }

    pub fn poll(&self, close: bool, frame: i64) -> Result<BridgeEditorPoll, BridgeError> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.inner.poll(close, frame);
        #[cfg(target_arch = "wasm32")]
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
