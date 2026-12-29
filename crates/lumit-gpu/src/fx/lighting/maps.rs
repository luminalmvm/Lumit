use super::LightingFx;
use crate::mesh::shadow::ShadowMaps;

pub(crate) struct MapViews {
    models: wgpu::TextureView,
    clouds: wgpu::TextureView,
}

pub(crate) fn map_layout(
    (first, clouds): (u32, u32),
    stages: wgpu::ShaderStages,
) -> [wgpu::BindGroupLayoutEntry; 5] {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty,
        count: None,
    };
    let array = |sample_type| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    [
        entry(first, array(wgpu::TextureSampleType::Depth)),
        entry(
            first + 1,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
        ),
        entry(first + 2, uniform),
        entry(
            clouds,
            array(wgpu::TextureSampleType::Float { filterable: true }),
        ),
        entry(clouds + 1, uniform),
    ]
}

impl LightingFx {
    pub(crate) fn map_views(&self, maps: Option<&ShadowMaps>) -> MapViews {
        let array = |t: &wgpu::Texture| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        MapViews {
            models: array(
                maps.and_then(ShadowMaps::models)
                    .map_or(&self.no_maps.0, |m| m.0),
            ),
            clouds: array(
                maps.and_then(ShadowMaps::clouds)
                    .map_or(&self.empty, |c| c.0),
            ),
        }
    }

    pub(crate) fn map_entries<'a>(
        &'a self,
        (first, clouds): (u32, u32),
        views: &'a MapViews,
        maps: Option<&'a ShadowMaps>,
    ) -> [wgpu::BindGroupEntry<'a>; 5] {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let models = maps.and_then(ShadowMaps::models);
        let shades = maps.and_then(ShadowMaps::clouds);
        [
            entry(first, wgpu::BindingResource::TextureView(&views.models)),
            entry(first + 1, wgpu::BindingResource::Sampler(&self.map_sampler)),
            entry(
                first + 2,
                models.map_or(&self.no_maps.1, |m| m.1).as_entire_binding(),
            ),
            entry(clouds, wgpu::BindingResource::TextureView(&views.clouds)),
            entry(
                clouds + 1,
                shades.map_or(&self.no_shades, |c| c.1).as_entire_binding(),
            ),
        ]
    }
}
