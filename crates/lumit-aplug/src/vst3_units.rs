use std::collections::BTreeMap;

use vst3::ComPtr;
use vst3::Steinberg::kResultOk;
use vst3::Steinberg::Vst::{
    kNoParentUnitId, kRootUnitId, IEditController, IUnitInfo, IUnitInfoTrait, UnitID, UnitInfo,
};

use crate::vst3::wide_text;

pub(crate) struct Units(BTreeMap<UnitID, (UnitID, String)>);

impl Units {
    pub(crate) fn of(controller: &ComPtr<IEditController>) -> Self {
        let mut units = BTreeMap::new();
        let Some(info) = controller.cast::<IUnitInfo>() else {
            return Self(units);
        };
        // SAFETY: the controller's own function, on a live controller.
        let count = unsafe { info.getUnitCount() };
        for index in 0..count {
            let mut unit = UnitInfo {
                id: kRootUnitId,
                parentUnitId: kNoParentUnitId,
                name: [0; 128],
                programListId: -1,
            };
            // SAFETY: `index` is below the count just reported, and `unit` is a
            // writable `UnitInfo`.
            if unsafe { info.getUnitInfo(index, &mut unit) } == kResultOk && unit.id != kRootUnitId
            {
                units.insert(unit.id, (unit.parentUnitId, wide_text(&unit.name)));
            }
        }
        Self(units)
    }

    pub(crate) fn path(&self, mut unit: UnitID) -> String {
        let mut names = Vec::new();
        while let Some((parent, name)) = self.0.get(&unit) {
            if names.len() == self.0.len() {
                break;
            }
            names.push(name.replace('/', " "));
            unit = *parent;
        }
        names.reverse();
        names.join("/")
    }
}
