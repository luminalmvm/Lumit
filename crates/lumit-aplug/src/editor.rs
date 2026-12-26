use crate::def::{BrokerHost, InstanceSetup};
use crate::ipc::broker::{module_broker, BrokerError};
use crate::ipc::proto::{EditorCommand, EditorPlacement, EditorStatus, PortSetup};
use lumit_core::fx::registry::AudioInstance;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

struct LiveInstance {
    module: PathBuf,
    stamp: Option<(u64, u64)>,
    plugin: String,
    ports: PortSetup,
    rate: u32,
    state: u64,
    host: Weak<BrokerHost>,
}

static PLAYBACK: OnceLock<Mutex<BTreeMap<AudioInstance, LiveInstance>>> = OnceLock::new();

fn fingerprint(state: Option<&[u8]>) -> u64 {
    let mut hash = DefaultHasher::new();
    state.hash(&mut hash);
    hash.finish()
}

pub(crate) fn playback_instance(
    id: AudioInstance,
    module: &Path,
    setup: &InstanceSetup,
    ports: PortSetup,
) -> Result<Arc<BrokerHost>, BrokerError> {
    let table = PLAYBACK.get_or_init(Mutex::default);
    let state = fingerprint(setup.state.as_deref());
    let stamp = crate::discover::stamp_of(module);
    let matching = |entries: &BTreeMap<AudioInstance, LiveInstance>| {
        entries
            .get(&id)
            .filter(|entry| {
                entry.module == module
                    && entry.stamp == stamp
                    && entry.plugin == setup.plugin_id
                    && entry.ports == ports
                    && entry.rate == setup.rate
                    && entry.state == state
            })
            .and_then(|entry| entry.host.upgrade())
    };
    if let Some(host) = matching(&table.lock().unwrap_or_else(PoisonError::into_inner)) {
        return Ok(host);
    }
    let candidate = Arc::new(BrokerHost::open_routed(
        module_broker(module)?,
        setup,
        ports,
    )?);
    let mut entries = table.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(host) = matching(&entries) {
        drop(entries);
        return Ok(host);
    }
    entries.retain(|_, entry| entry.host.strong_count() > 0);
    entries.insert(
        id,
        LiveInstance {
            module: module.to_owned(),
            stamp,
            plugin: setup.plugin_id.clone(),
            ports,
            rate: setup.rate,
            state,
            host: Arc::downgrade(&candidate),
        },
    );
    Ok(candidate)
}

pub struct EditorSession {
    effect: AudioInstance,
    host: Arc<BrokerHost>,
    title: String,
    placement: EditorPlacement,
    signal: Option<Arc<dyn Fn(bool) + Send + Sync>>,
}

impl EditorSession {
    pub fn open(
        effect: AudioInstance,
        module: &Path,
        setup: &InstanceSetup,
        title: String,
        ports: PortSetup,
        placement: EditorPlacement,
    ) -> Result<Self, BrokerError> {
        let host = playback_instance(effect, module, setup, ports)?;
        let session = Self {
            effect,
            host,
            title,
            placement,
            signal: None,
        };
        session.show()?;
        let host = &session.host;
        host.editor_open.store(true, Ordering::Relaxed);
        Ok(session)
    }

    pub fn watch(&mut self, signal: Arc<dyn Fn(bool) + Send + Sync>) -> Result<(), BrokerError> {
        self.host
            .broker
            .with(|broker| broker.watch_editor(self.host.instance, &signal))?;
        self.signal = Some(signal);
        Ok(())
    }

    pub fn show(&self) -> Result<(), BrokerError> {
        crate::ipc::broker::Broker::editor_shared(
            &self.host.broker,
            self.host.instance,
            EditorCommand::Show {
                title: self.title.clone(),
                placement: self.placement.clone(),
            },
        )
        .map(|_| ())
    }

    pub fn poll(&self, close: bool) -> Result<EditorStatus, BrokerError> {
        let command = if close {
            EditorCommand::Close
        } else {
            EditorCommand::Poll
        };
        crate::ipc::broker::Broker::editor_shared(&self.host.broker, self.host.instance, command)
    }

    pub fn accept(&self, through: u64) -> Result<(), BrokerError> {
        self.host
            .broker
            .with(|broker| broker.accept_editor(self.host.instance, through))
    }

    pub fn accept_state(&self, state: &[u8]) {
        let Some(table) = PLAYBACK.get() else {
            return;
        };
        let mut entries = table.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = entries.get_mut(&self.effect) {
            if entry.host.ptr_eq(&Arc::downgrade(&self.host)) {
                entry.state = fingerprint(Some(state));
            }
        }
    }
}

impl Drop for EditorSession {
    fn drop(&mut self) {
        self.host.editor_open.store(false, Ordering::Relaxed);
    }
}
