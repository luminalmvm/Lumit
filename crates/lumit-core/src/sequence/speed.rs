use super::Clip;

impl Clip {
    pub fn speed_at(&self, lt: f64) -> f64 {
        crate::retime::property_speed_at(self.retime.as_ref(), lt - self.place_start.to_f64())
    }
}
