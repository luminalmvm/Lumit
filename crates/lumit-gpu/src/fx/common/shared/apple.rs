#![allow(unexpected_cfgs)]

use super::{GpuContext, SharedHandle};
use ::metal::foreign_types::ForeignType;
use ::metal::objc::{msg_send, sel, sel_impl};
use ::metal::{Buffer, Device, MTLBuffer, MTLResourceOptions};
use memmap2::MmapRaw;
use rustix::shm::{Mode, OFlags};
use std::hash::BuildHasher;
use std::sync::Arc;
use wgpu::hal::api::Metal;

pub(super) const ALIGNMENT: u64 = 16384;

pub(super) struct Export {
    pub(super) uuid: [u8; 16],
    pub(super) allocation: u64,
    pub(super) handle: Arc<SharedHandle>,
    _mapping: MmapRaw,
    _reservation: lumit_budget::Reservation,
}

impl Export {
    pub(super) fn new(ctx: &GpuContext, size: u64) -> Option<(Self, wgpu::Buffer)> {
        let device = unsafe {
            ctx.device
                .as_hal::<Metal, _, _>(|hal| Some(hal?.raw_device().lock().clone()))?
        };
        if !device.has_unified_memory() || size > device.max_buffer_length() {
            return None;
        }
        let reservation = ctx.reserve_fresh(size).ok()?;
        let key = std::hash::RandomState::new().hash_one(std::process::id());
        let name = format!("/lumit-{key:016x}");
        let fd = rustix::shm::open(
            name.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR,
            Mode::RUSR | Mode::WUSR,
        )
        .ok()?;
        rustix::shm::unlink(name.as_str()).ok()?;
        rustix::fs::ftruncate(&fd, size).ok()?;
        let mapping = MmapRaw::map_raw(&fd).ok()?;
        if mapping.len() as u64 != size {
            return None;
        }
        let buffer = wrap(&device, mapping.as_mut_ptr(), size)?;
        let buffer = unsafe {
            let hal = wgpu::hal::metal::Device::buffer_from_raw(buffer, size);
            ctx.device
                .create_buffer_from_hal::<Metal>(hal, &super::descriptor(size))
        };
        let export = Self {
            uuid: u128::from(device.registry_id()).to_le_bytes(),
            allocation: size,
            handle: Arc::new(fd),
            _mapping: mapping,
            _reservation: reservation,
        };
        Some((export, buffer))
    }
}

fn wrap(device: &Device, bytes: *mut u8, size: u64) -> Option<Buffer> {
    unsafe {
        let buffer: *mut MTLBuffer = msg_send![&**device,
            newBufferWithBytesNoCopy:bytes
            length:size
            options:MTLResourceOptions::StorageModeShared
            deallocator:std::ptr::null::<std::ffi::c_void>()
        ];
        if buffer.is_null() {
            return None;
        }
        Some(Buffer::from_ptr(buffer))
    }
}
