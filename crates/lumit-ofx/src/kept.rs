use uuid::Uuid;

use crate::describe::Context;
use crate::instance::ParamSnapshot;
use crate::ipc::broker::Broker;
use crate::ipc::proto::InstanceId;

pub(crate) const MOST: usize = 128;

#[derive(Default)]
pub(crate) struct Kept(Vec<(Uuid, InstanceId)>);

impl Kept {
    pub(crate) fn of(
        &mut self,
        broker: &mut Broker,
        (plugin, context): (u32, Context),
        effect: Uuid,
        params: &ParamSnapshot,
    ) -> Option<InstanceId> {
        if let Some(instance) = self.find(effect) {
            return Some(instance);
        }
        if let Some(spare) = self.spare() {
            let _ = broker.destroy(spare);
        }
        let made = broker.create_instance(plugin, context, params.clone());
        let instance = made.ok()?;
        self.0.push((effect, instance));
        Some(instance)
    }

    fn find(&mut self, effect: Uuid) -> Option<InstanceId> {
        let at = self.0.iter().position(|(id, _)| *id == effect)?;
        self.0[at..].rotate_left(1);
        self.0.last().map(|(_, instance)| *instance)
    }

    fn spare(&mut self) -> Option<InstanceId> {
        (self.0.len() >= MOST).then(|| self.0.remove(0).1)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_instance_used_longest_ago_is_let_go() {
        let mut kept = super::Kept::default();
        let ids: Vec<_> = (0..super::MOST).map(|_| uuid::Uuid::now_v7()).collect();
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(kept.spare(), None);
            kept.0.push((*id, n as _));
        }
        assert_eq!(kept.find(ids[0]), Some(0));
        assert_eq!(kept.spare(), Some(1));
        assert_eq!((kept.find(ids[1]), kept.find(ids[0])), (None, Some(0)));
        assert_eq!(kept.spare(), None);
    }
}
