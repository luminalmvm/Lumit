use super::{lock, Device};
use lumit_audio::ClockHandle;
#[cfg(not(target_arch = "wasm32"))]
use lumit_core::time::Rational;
use uuid::Uuid;

pub(crate) struct Transport {
    clock: ClockHandle,
    offset_ms: i32,
    #[cfg(not(target_arch = "wasm32"))]
    now: u64,
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(crate) fn playing_seconds(comp: Uuid) -> Option<f64> {
    let st = super::AUDIO.get()?.try_lock().ok()?;
    if st.loaded_comp != Some(comp) {
        return None;
    }
    let (seconds, playing) = super::heard(&st)?;
    playing.then_some(seconds)
}

pub(crate) fn for_mix(doc: Uuid, comp: Uuid) -> Option<Transport> {
    let st = lock();
    if st.loaded_comp != Some(comp) || st.loaded_plan.as_ref()?.doc.as_ref()?.id != doc {
        return None;
    }
    let Device::Ready { clock, .. } = &st.device else {
        return None;
    };
    Some(Transport {
        clock: clock.clone(),
        offset_ms: st.offset_ms,
        #[cfg(not(target_arch = "wasm32"))]
        now: lumit_audio::transport::now(),
    })
}

impl Transport {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn event(&self, age_ns: u64) -> Option<Rational> {
        let sample = self.clock.event_sample(self.now, age_ns, self.offset_ms)?;
        Rational::new(
            i64::try_from(sample).ok()?,
            i64::from(self.clock.device_rate()),
        )
        .ok()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn recording(&self, armed: u64, first_sample: u64) -> Option<Rational> {
        let output = self.clock.first_output_since(armed)?;
        recorded_start(output, first_sample, self.offset_ms)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn recorded_start(
    output: lumit_audio::transport::Playhead,
    first_sample: u64,
    offset_ms: i32,
) -> Option<Rational> {
    let gap =
        i128::from(first_sample) - i128::from(output.heard_ns) - i128::from(offset_ms) * 1_000_000;
    let base = Rational::new(i64::try_from(output.frame).ok()?, i64::from(output.rate)).ok()?;
    base.checked_add(Rational::from_i128(gap, 1_000_000_000).ok()?)
        .ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_captured_impulse_maps_to_the_heard_sample_across_device_rates(
) -> Result<(), lumit_core::time::TimeError> {
    let output = lumit_audio::transport::Playhead {
        frame: 88200,
        rate: 44100,
        heard_ns: 5_000_000_000,
    };
    let origin =
        recorded_start(output, 4_908_000_000, 8).ok_or(lumit_core::time::TimeError::Overflow)?;
    let impulse = origin.checked_add(Rational::new(4800, 48000)?)?;
    assert_eq!(impulse, Rational::new(2, 1)?);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn committed(
    doc: std::sync::Arc<lumit_core::model::Document>,
    comp: Uuid,
    effect: Uuid,
    values: &[(lumit_core::fx::params::ParamId, f64)],
) {
    let mut st = lock();
    if let Some(loaded) = st.loaded_plan.as_ref().filter(|plan| {
        st.loaded_comp == Some(comp) && plan.doc.as_ref().is_some_and(|d| d.id == doc.id)
    }) {
        loaded
            .effect_preview
            .hand_off(effect, values, super::automation::next_edit());
        super::kick_prepare(&mut st, comp, doc);
    } else {
        drop(st);
        super::refresh_effect_mix(doc);
    }
}
