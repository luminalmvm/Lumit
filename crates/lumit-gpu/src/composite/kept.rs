use super::Compositor;

impl Compositor {
    pub fn drop_unreserved(&self) {
        if let Ok(mut k) = self.kept.lock() {
            if k.as_ref().is_some_and(|(_, held)| held.is_none()) {
                k.take();
            }
        }
        if let Ok(mut k) = self.mb_kept.lock() {
            if k.as_ref().is_some_and(|(_, held)| held.is_none()) {
                k.take();
            }
        }
    }
}
