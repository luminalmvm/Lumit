use super::Clip;

impl Clip {
    pub fn speed_at(&self, lt: f64) -> f64 {
        let along = crate::time::layer_time(lt, self.place_start);
        crate::retime::property_speed_at(self.retime.as_ref(), along)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::anim::{Animation, Keyframe, Property, SideInterp};
    use crate::retime::{property_speed_at, FlowParams};
    use crate::time::Rational;

    #[test]
    fn the_first_and_last_moments_of_a_clip_run_at_its_own_speed() {
        let key = |at: i64, value: f64| Keyframe {
            time: Rational::new(at, 24).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let map = |keys| Property {
            animation: Animation::Keyframed(keys),
            extra: Default::default(),
        };
        let near = |got: f64, want: f64| assert!((got - want).abs() < 1e-6, "{got}, not {want}");
        let ramp = map(vec![key(0, 0.11), key(12, 0.61), key(24, 0.76)]);
        for (at, speed) in [(0.0, 1.0), (0.25, 1.0), (0.5, 0.3), (0.9, 0.3), (1.0, 0.3)] {
            near(property_speed_at(Some(&ramp), at), speed);
        }
        near(property_speed_at(Some(&ramp), 1.5), 0.0);

        let whole = map(vec![key(0, 0.11), key(48, 2.11)]);
        let flow = FlowParams::default();
        for frame in 0..48 {
            let speed = property_speed_at(Some(&whole), f64::from(frame) / 24.0);
            assert!(!flow.engages(24.0, 24.0, speed), "frame {frame}: {speed}");
        }
    }
}
