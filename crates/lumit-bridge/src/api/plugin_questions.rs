use flutter_rust_bridge::frb;

use crate::api::BridgeError;
use crate::frb_generated::StreamSink;

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgePluginAsk {
    Question {
        id: u32,
        plugin: String,
        text: String,
    },
    Withdrawn {
        id: u32,
    },
}

pub fn plugin_questions(sink: StreamSink<BridgePluginAsk>) -> Result<(), BridgeError> {
    #[cfg(not(target_arch = "wasm32"))]
    crate::plugin_questions::listen(sink);
    #[cfg(target_arch = "wasm32")]
    drop(sink);
    Ok(())
}

#[frb(sync)]
pub fn answer_plugin_question(id: u32, yes: Option<bool>) {
    #[cfg(not(target_arch = "wasm32"))]
    crate::plugin_questions::answer(id, yes);
    #[cfg(target_arch = "wasm32")]
    let _ = (id, yes);
}
