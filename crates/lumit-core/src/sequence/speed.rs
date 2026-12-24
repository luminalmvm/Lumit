use super::Clip;

impl Clip {
    pub fn speed_at(&self, lt: f64) -> f64 {
        let along = crate::time::layer_time(lt, self.place_start);
        crate::retime::property_speed_at(self.retime.as_ref(), along)
    }
}
