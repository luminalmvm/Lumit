use std::time::{Duration, Instant};

use super::{Broker, Fault, MAX_NOTES};
use crate::ffi::message_types;
use crate::ipc::proto::HostMessage;
use crate::suites::message::{ask, Question, Reply};

impl Broker {
    pub(super) fn note(&mut self, kind: String, text: String) {
        if self.notes.len() >= MAX_NOTES {
            self.notes.remove(0);
        }
        self.notes.push((kind, text));
    }

    pub(super) fn answer(&mut self, asking: &HostMessage, text: String) -> Result<Duration, Fault> {
        self.asked = true;
        let asked = Instant::now();
        let plugin = self.plugin_of(asking);
        let reply = ask(&Question {
            plugin: &plugin,
            text: &text,
        });
        if reply.is_none() {
            self.note(message_types::QUESTION.to_owned(), text);
        }
        self.send(&HostMessage::Answer {
            reply: reply.unwrap_or(Reply::Default),
        })
        .map_err(|_| Fault::Gone)?;
        Ok(asked.elapsed())
    }

    fn plugin_of(&self, asking: &HostMessage) -> String {
        let plugin = match asking {
            HostMessage::CreateInstance { plugin, .. } => Some(*plugin),
            HostMessage::ParamSnapshot { instance, .. }
            | HostMessage::Press { instance, .. }
            | HostMessage::Settle { instance, .. }
            | HostMessage::Render { instance, .. }
            | HostMessage::Destroy { instance } => {
                self.instances.get(instance).map(|record| record.plugin)
            }
            _ => None,
        };
        plugin
            .and_then(|plugin| self.descriptors.get(plugin as usize))
            .map(|descriptor| descriptor.label.clone())
            .unwrap_or_default()
    }
}
