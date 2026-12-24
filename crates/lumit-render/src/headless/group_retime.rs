use std::{borrow::Cow, collections::HashMap, sync::Arc};

use lumit_core::{
    anim::Property,
    group::retime::{active, GroupClocks},
    model::Composition,
};
use uuid::Uuid;

use crate::mix::jobs::{retimed_reach, BusRetime, Carrier, Retimed};

pub(super) struct GroupBuses<'a> {
    clocks: GroupClocks<'a>,
    carriers: HashMap<Uuid, Carrier>,
}

impl<'a> GroupBuses<'a> {
    pub fn new(comp: &'a Composition, base_s: f64) -> Self {
        let span = (base_s, base_s + comp.duration.0.to_f64());
        let carriers = comp
            .groups
            .iter()
            .filter(|group| active(group))
            .filter_map(|group| {
                let retime = Retimed {
                    map: group.retime.clone()?,
                    origin_s: base_s,
                    comp_start_s: base_s,
                    held: None,
                    pitch_follows_speed: true,
                };
                Some((
                    group.id,
                    Carrier {
                        volume: Property::zero(),
                        pan: Property::zero(),
                        offset_s: base_s,
                        fade: None,
                        driven: None,
                        chain: None,
                        scope: None,
                        retime: Some(Arc::new(BusRetime {
                            retime,
                            separate_strips: true,
                            zero_s: base_s,
                            span,
                        })),
                    },
                ))
            })
            .collect();
        Self {
            clocks: GroupClocks::new(comp),
            carriers,
        }
    }

    pub fn for_layer<'b>(
        &self,
        id: Uuid,
        chain: &'b [Carrier],
        mut span: (f64, f64),
    ) -> (Cow<'b, [Carrier]>, (f64, f64)) {
        let mut chain = Cow::Borrowed(chain);
        for group in self.clocks.groups(id) {
            let Some(carrier) = self.carriers.get(&group.id) else {
                continue;
            };
            let Some(bus) = &carrier.retime else { continue };
            let input = (span.0.max(bus.span.0), span.1.min(bus.span.1));
            if input.1 <= input.0 {
                return (chain, (0.0, 0.0));
            }
            let Some((lo, hi)) = retimed_reach(&bus.retime, input) else {
                return (chain, (0.0, 0.0));
            };
            span = (bus.zero_s + lo, bus.zero_s + hi);
            chain.to_mut().push(carrier.clone());
        }
        (chain, span)
    }
}
