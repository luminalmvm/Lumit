use crate::GpuContext;
use ash::vk;
pub(super) type Kind = ash::vk::ExternalMemoryHandleTypeFlags;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11Texture2D, D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory4, IDXGIResource1,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
    DXGI_QUERY_VIDEO_MEMORY_INFO, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE,
};

/// # Safety
/// `device` must be a D3D11 device on the card wgpu draws with.
pub(super) unsafe fn source(
    gpu: &GpuContext,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(wgpu::Texture, isize, ID3D11Texture2D), String> {
    let misc = (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32;
    let mut made: Option<ID3D11Texture2D> = None;
    device
        .CreateTexture2D(&super::bgra(width, height, misc), None, Some(&mut made))
        .map_err(|e| format!("shared texture: CreateTexture2D failed: {e}"))?;
    let view = made.ok_or("shared texture: D3D11 texture is null")?;
    let handle = view
        .cast::<IDXGIResource1>()
        .and_then(|resource| {
            resource.CreateSharedHandle(
                None,
                DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
                PCWSTR::null(),
            )
        })
        .map_err(|e| format!("shared texture: CreateSharedHandle failed: {e}"))?;
    match import(gpu, handle, Kind::D3D11_TEXTURE, width, height) {
        Ok(texture) => Ok((texture, handle.0 as isize, view)),
        Err(err) => {
            let _ = CloseHandle(handle);
            Err(err)
        }
    }
}

/// # Safety
/// `handle` must name a live BGRA texture of this size on the card wgpu draws with.
pub(super) unsafe fn import(
    gpu: &GpuContext,
    handle: HANDLE,
    kind: Kind,
    width: u32,
    height: u32,
) -> Result<wgpu::Texture, String> {
    if !imports(gpu, kind) {
        return Err("shared texture: the Vulkan driver does not import D3D11 textures".into());
    }
    let desc = super::target(width, height);
    let hal_desc = wgpu::hal::TextureDescriptor {
        label: desc.label,
        size: desc.size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: desc.dimension,
        format: desc.format,
        usage: wgpu::hal::TextureUses::COPY_DST,
        memory_flags: wgpu::hal::MemoryFlags::empty(),
        view_formats: Vec::new(),
    };
    let imported = gpu
        .device
        .as_hal::<wgpu::hal::api::Vulkan, _, _>(|hal_device| {
            hal_device
                .ok_or_else(|| super::NOT_ON_CARD.to_string())?
                .texture_from_d3d11_shared_handle(handle, kind, &hal_desc)
                .map_err(|e| format!("shared texture: the Vulkan import failed: {e}"))
        });
    Ok(gpu
        .device
        .create_texture_from_hal::<wgpu::hal::api::Vulkan>(imported?, &desc))
}

fn imports(gpu: &GpuContext, kind: Kind) -> bool {
    // SAFETY: asks the driver about a format and nothing else; the 1.1
    // entry point is called only when the instance has it.
    unsafe {
        gpu.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
            let device = device?;
            let instance = device.shared_instance();
            if instance.instance_api_version() < vk::API_VERSION_1_1 {
                return None;
            }
            let mut external =
                vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(kind);
            let asked = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(vk::Format::B8G8R8A8_UNORM)
                .ty(vk::ImageType::TYPE_2D)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(vk::ImageUsageFlags::TRANSFER_DST)
                .push_next(&mut external);
            let mut found = vk::ExternalImageFormatProperties::default();
            let mut said = vk::ImageFormatProperties2::default().push_next(&mut found);
            instance
                .raw_instance()
                .get_physical_device_image_format_properties2(
                    device.raw_physical_device(),
                    &asked,
                    &mut said,
                )
                .ok()?;
            Some(
                found
                    .external_memory_properties
                    .external_memory_features
                    .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE),
            )
        })
    }
    .unwrap_or(false)
}

pub(super) fn luid(gpu: &GpuContext) -> Option<LUID> {
    // SAFETY: reads the physical device's properties and nothing else.
    unsafe {
        gpu.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|device| {
            let device = device?;
            luid_of(device.shared_instance(), device.raw_physical_device())
        })
    }
}

pub(super) fn adapter_luid(adapter: &wgpu::Adapter) -> Option<LUID> {
    // SAFETY: reads the physical device's properties and nothing else.
    unsafe {
        adapter.as_hal::<wgpu::hal::api::Vulkan, _, _>(|adapter| {
            let adapter = adapter?;
            luid_of(adapter.shared_instance(), adapter.raw_physical_device())
        })
    }
}

fn luid_of(
    instance: &wgpu::hal::vulkan::InstanceShared,
    physical: vk::PhysicalDevice,
) -> Option<LUID> {
    if instance.instance_api_version() < vk::API_VERSION_1_1 {
        return None;
    }
    let mut id = vk::PhysicalDeviceIDProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
    // SAFETY: `physical` is one of `instance`'s cards, and the 1.1 entry
    // point is called only when the instance has it.
    unsafe {
        instance
            .raw_instance()
            .get_physical_device_properties2(physical, &mut properties);
    }
    let value = u64::from_le_bytes((id.device_luid_valid != vk::FALSE).then_some(id.device_luid)?);
    Some(LUID {
        LowPart: value as u32,
        HighPart: (value >> 32) as i32,
    })
}

struct Adapter3(IDXGIAdapter3);

// SAFETY: DXGI adapters are free-threaded.
unsafe impl Send for Adapter3 {}

static ADAPTERS: std::sync::Mutex<Vec<(u64, Adapter3)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn card_usage(gpu: &GpuContext) -> Option<u64> {
    let luid = luid(gpu)?;
    let key = (u64::from(luid.HighPart as u32) << 32) | u64::from(luid.LowPart);
    let held = ADAPTERS.lock().ok().and_then(|adapters| {
        adapters
            .iter()
            .find(|(at, _)| *at == key)
            .map(|(_, adapter)| adapter.0.clone())
    });
    let adapter = match held {
        Some(adapter) => adapter,
        None => {
            // SAFETY: plain COM creation and lookup, each result checked.
            let adapter = unsafe {
                CreateDXGIFactory1::<IDXGIFactory4>()
                    .ok()?
                    .EnumAdapterByLuid::<IDXGIAdapter3>(luid)
                    .ok()?
            };
            if let Ok(mut adapters) = ADAPTERS.lock() {
                adapters.push((key, Adapter3(adapter.clone())));
            }
            adapter
        }
    };
    let read = |group| {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: a live adapter this holds a reference to, and a zeroed out
        // value of the type the call writes.
        unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut info) }
            .ok()
            .map(|()| info.CurrentUsage)
    };
    let local = read(DXGI_MEMORY_SEGMENT_GROUP_LOCAL)?;
    let shared = if gpu.unified_memory {
        read(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL)?
    } else {
        0
    };
    Some(local + shared)
}
