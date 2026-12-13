use crate::GpuContext;
use std::cell::RefCell;
use std::collections::HashMap;

pub(super) type Views = RefCell<HashMap<wgpu::Texture, wgpu::TextureView>>;

impl GpuContext {
    pub(crate) fn image_view(&self, image: &wgpu::Texture) -> wgpu::TextureView {
        if self.frame_depth.get() == 0 {
            return image.create_view(&Default::default());
        }
        self.image_views
            .borrow_mut()
            .entry(image.clone())
            .or_insert_with(|| image.create_view(&Default::default()))
            .clone()
    }

    pub(super) fn release_image_views(&self) {
        self.image_views.borrow_mut().clear();
    }
}
