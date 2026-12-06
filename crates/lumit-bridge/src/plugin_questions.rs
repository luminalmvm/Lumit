use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Mutex;
use std::time::Duration;

use lumit_ofx::suites::message::{Question, Reply};

use crate::api::plugin_questions::BridgePluginAsk;
use crate::frb_generated::StreamSink;

const PATIENCE: Duration = Duration::from_secs(60);

static SINK: Mutex<Option<StreamSink<BridgePluginAsk>>> = Mutex::new(None);
static WAITING: Mutex<BTreeMap<u32, SyncSender<Reply>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn listen(sink: StreamSink<BridgePluginAsk>) {
    if let Ok(mut held) = SINK.lock() {
        *held = Some(sink);
    }
    lumit_ofx::suites::message::ask_with(ask);
}

pub(crate) fn answer(id: u32, yes: Option<bool>) {
    let waiting = WAITING
        .lock()
        .ok()
        .and_then(|mut waiting| waiting.remove(&id));
    if let Some(waiting) = waiting {
        let _ = waiting.try_send(match yes {
            Some(true) => Reply::Yes,
            Some(false) => Reply::No,
            None => Reply::Default,
        });
    }
}

fn tell(ask: BridgePluginAsk) -> bool {
    let sink = SINK.lock().ok().and_then(|sink| sink.clone());
    sink.is_some_and(|sink| sink.add(ask).is_ok())
}

fn ask(question: &Question<'_>) -> Option<Reply> {
    if crate::export::export_running() {
        return None;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (reply, heard) = mpsc::sync_channel(1);
    WAITING.lock().ok()?.insert(id, reply);
    let asked = tell(BridgePluginAsk::Question {
        id,
        plugin: question.plugin.to_owned(),
        text: question.text.to_owned(),
    });
    let heard = if asked {
        heard.recv_timeout(PATIENCE).ok()
    } else {
        None
    };
    let unanswered = WAITING
        .lock()
        .ok()
        .and_then(|mut waiting| waiting.remove(&id))
        .is_some();
    if asked && unanswered {
        tell(BridgePluginAsk::Withdrawn { id });
    }
    heard.or(asked.then_some(Reply::Default))
}
