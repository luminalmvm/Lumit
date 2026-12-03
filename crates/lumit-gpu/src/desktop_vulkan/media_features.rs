//! Additional Vulkan 1.3 features used by FFmpeg's compute decoders.
//! wgpu requests promoted features using individual extension structs. Merge
//! into those existing structs when present: duplicate sTypes are invalid.
use ash::vk::{self, TaggedStructure};

#[derive(Clone, Default)]
pub struct MediaFeatures {
    pub v11: vk::PhysicalDeviceVulkan11Features<'static>,
    pub v12: vk::PhysicalDeviceVulkan12Features<'static>,
    pub v13: vk::PhysicalDeviceVulkan13Features<'static>,
    pub expect_assume: bool,
}

pub(super) unsafe fn create(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    mut info: vk::DeviceCreateInfo<'_>,
    has_expect_assume: bool,
) -> Result<(ash::Device, vk::PhysicalDeviceFeatures, MediaFeatures), vk::Result> {
    let mut have = MediaFeatures::default();
    let mut expect = vk::PhysicalDeviceShaderExpectAssumeFeaturesKHR::default();
    let mut support = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut have.v11)
        .push_next(&mut have.v12)
        .push_next(&mut have.v13);
    if has_expect_assume {
        support = support.push_next(&mut expect);
    }
    instance.get_physical_device_features2(physical, &mut support);
    let supported_core = support.features;
    let mut core = *info.p_enabled_features;
    macro_rules! enable_core {
        ($($field:ident),+) => { $(core.$field |= supported_core.$field;)+ };
    }
    enable_core!(
        shader_image_gather_extended,
        shader_storage_image_read_without_format,
        shader_storage_image_write_without_format,
        fragment_stores_and_atomics,
        vertex_pipeline_stores_and_atomics,
        shader_int64,
        shader_int16,
        shader_float64
    );
    info.p_enabled_features = &core;

    let mut enabled = MediaFeatures::default();
    // Each fallback lives through create_device below. The type tag identifies
    // the layout of an existing node. Only the listed VkBool32 fields change.
    macro_rules! merge {
        ($local:ident, $ty:ident, $version:ident, $($field:ident),+) => {
            let mut $local = vk::$ty::default();
            let mut next = info.p_next.cast_mut().cast::<vk::BaseOutStructure>();
            while !next.is_null() && (*next).s_type != vk::$ty::STRUCTURE_TYPE {
                next = (*next).p_next;
            }
            let ptr = if next.is_null() {
                $local.p_next = info.p_next.cast_mut();
                let ptr = std::ptr::from_mut(&mut $local);
                info.p_next = ptr.cast();
                ptr
            } else {
                next.cast::<vk::$ty>()
            };
            $(
                (*ptr).$field |= have.$version.$field;
                enabled.$version.$field = (*ptr).$field;
            )+
        };
    }
    merge!(
        ycbcr,
        PhysicalDeviceSamplerYcbcrConversionFeatures,
        v11,
        sampler_ycbcr_conversion
    );
    merge!(
        storage16,
        PhysicalDevice16BitStorageFeatures,
        v11,
        storage_push_constant16,
        storage_buffer16_bit_access,
        uniform_and_storage_buffer16_bit_access
    );
    merge!(
        timeline,
        PhysicalDeviceTimelineSemaphoreFeatures,
        v12,
        timeline_semaphore
    );
    merge!(
        block,
        PhysicalDeviceScalarBlockLayoutFeatures,
        v12,
        scalar_block_layout
    );
    merge!(
        address,
        PhysicalDeviceBufferDeviceAddressFeatures,
        v12,
        buffer_device_address
    );
    merge!(
        query,
        PhysicalDeviceHostQueryResetFeatures,
        v12,
        host_query_reset
    );
    merge!(
        storage8,
        PhysicalDevice8BitStorageFeatures,
        v12,
        storage_push_constant8,
        storage_buffer8_bit_access,
        uniform_and_storage_buffer8_bit_access
    );
    merge!(
        arithmetic,
        PhysicalDeviceShaderFloat16Int8Features,
        v12,
        shader_float16,
        shader_int8
    );
    merge!(
        atomic,
        PhysicalDeviceShaderAtomicInt64Features,
        v12,
        shader_buffer_int64_atomics,
        shader_shared_int64_atomics
    );
    merge!(
        memory,
        PhysicalDeviceVulkanMemoryModelFeatures,
        v12,
        vulkan_memory_model,
        vulkan_memory_model_device_scope,
        vulkan_memory_model_availability_visibility_chains
    );
    merge!(
        layout,
        PhysicalDeviceUniformBufferStandardLayoutFeatures,
        v12,
        uniform_buffer_standard_layout
    );
    merge!(
        subgroup_types,
        PhysicalDeviceShaderSubgroupExtendedTypesFeatures,
        v12,
        shader_subgroup_extended_types
    );
    merge!(
        indexing,
        PhysicalDeviceDescriptorIndexingFeatures,
        v12,
        runtime_descriptor_array,
        shader_uniform_buffer_array_non_uniform_indexing,
        shader_sampled_image_array_non_uniform_indexing,
        shader_storage_buffer_array_non_uniform_indexing,
        shader_storage_image_array_non_uniform_indexing
    );
    merge!(
        rendering,
        PhysicalDeviceDynamicRenderingFeatures,
        v13,
        dynamic_rendering
    );
    merge!(
        maintenance,
        PhysicalDeviceMaintenance4Features,
        v13,
        maintenance4
    );
    merge!(
        sync,
        PhysicalDeviceSynchronization2Features,
        v13,
        synchronization2
    );
    merge!(
        subgroups,
        PhysicalDeviceSubgroupSizeControlFeatures,
        v13,
        compute_full_subgroups,
        subgroup_size_control
    );
    merge!(
        zero,
        PhysicalDeviceZeroInitializeWorkgroupMemoryFeatures,
        v13,
        shader_zero_initialize_workgroup_memory
    );
    enabled.expect_assume = has_expect_assume && expect.shader_expect_assume != vk::FALSE;
    if enabled.expect_assume {
        expect.p_next = info.p_next.cast_mut();
        info.p_next = std::ptr::from_ref(&expect).cast();
    }
    Ok((
        instance.create_device(physical, &info, None)?,
        core,
        enabled,
    ))
}
