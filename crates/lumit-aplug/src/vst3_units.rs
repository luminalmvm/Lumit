use std::collections::BTreeMap;

use vst3::ComPtr;
use vst3::Steinberg::kResultOk;
use vst3::Steinberg::Vst::{
    kNoParentUnitId, kRootUnitId, IEditController, IUnitInfo, IUnitInfoTrait, ParameterInfo,
    ParameterInfo_::ParameterFlags_, UnitID, UnitInfo,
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

/// One VST3 parameter's flags, in CLAP's word.
///
/// The two standards ask the same four questions with different spellings, so
/// the answer is translated once, here, and
/// [`ParamDescription::row_worthy`](crate::describe::ParamDescription::row_worthy)
/// stays one rule for both.
pub(crate) fn clap_flags_of(info: &ParameterInfo, reach: f64) -> u32 {
    use clap_sys::ext::params::{
        CLAP_PARAM_IS_AUTOMATABLE, CLAP_PARAM_IS_BYPASS, CLAP_PARAM_IS_HIDDEN,
        CLAP_PARAM_IS_READONLY, CLAP_PARAM_IS_STEPPED,
    };
    let mut flags = 0;
    if info.flags & ParameterFlags_::kCanAutomate != 0 {
        flags |= CLAP_PARAM_IS_AUTOMATABLE;
    }
    if info.flags & ParameterFlags_::kIsHidden != 0 {
        flags |= CLAP_PARAM_IS_HIDDEN;
    }
    if info.flags & ParameterFlags_::kIsReadOnly != 0 {
        flags |= CLAP_PARAM_IS_READONLY;
    }
    if info.flags & ParameterFlags_::kIsBypass != 0 {
        flags |= CLAP_PARAM_IS_BYPASS;
    }
    if info.stepCount > 0 && reach + 1e-6 >= f64::from(info.stepCount) {
        flags |= CLAP_PARAM_IS_STEPPED;
    }
    flags
}
