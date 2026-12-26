use crate::{unencoded, ColourEngine, GpuContext};
use std::cell::RefCell;
use std::collections::HashMap;
use wgpu::{Extent3d, Texture, TextureFormat, TextureUsages};

pub(super) type Views = RefCell<HashMap<wgpu::Texture, wgpu::TextureView>>;

impl GpuContext {
    pub(super) fn colour_target(
        &self,
        label: &str,
        size: Extent3d,
        format: TextureFormat,
        mut usage: TextureUsages,
        mut plain: Option<TextureFormat>,
    ) -> Texture {
        if cfg!(all(
            feature = "desktop-vulkan",
            any(windows, target_os = "linux")
        )) && format.is_srgb()
            && usage.contains(TextureUsages::COPY_SRC)
        {
            plain = Some(unencoded(format));
            usage |= TextureUsages::COPY_DST;
        }
        self.make_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | TextureUsages::TEXTURE_BINDING,
            view_formats: plain.as_slice(),
        })
    }

    pub fn display8_texture(&self, width: u32, height: u32, bgra: bool) -> Option<Texture> {
        if width == 0
            || height == 0
            || width.max(height) > self.device.limits().max_texture_dimension_2d
        {
            return None;
        }
        Some(self.colour_target(
            "frame-display8-upload",
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            ColourEngine::display8_format(bgra),
            TextureUsages::COPY_SRC | TextureUsages::COPY_DST,
            None,
        ))
    }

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
