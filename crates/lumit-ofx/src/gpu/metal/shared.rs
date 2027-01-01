#![allow(unexpected_cfgs)]

use super::super::shared::SharedHandle;
use super::Metal;
use ::metal::foreign_types::ForeignType;
use ::metal::objc::{msg_send, sel, sel_impl};
use ::metal::{Buffer, Device, MTLBuffer, MTLResourceOptions};
use memmap2::MmapRaw;

pub(crate) struct Mapping {
    planes: Vec<Buffer>,
    _mapping: MmapRaw,
}

impl Mapping {
    pub(crate) fn open(
        handle: SharedHandle,
        uuid: [u8; 16],
        allocation: u64,
        size: u64,
        stride: u64,
    ) -> Option<Self> {
        let card = super::super::CARD.get()?;
        let metal = card.metal.get(|| Metal::open(card.adapter.as_deref()))?;
        let device = &metal.device;
        if !device.has_unified_memory()
            || u128::from(device.registry_id()).to_le_bytes() != uuid
            || allocation > device.max_buffer_length()
            || !stride.is_multiple_of(16384)
        {
            return None;
        }
        let mapping = MmapRaw::map_raw(&handle).ok()?;
        if mapping.len() as u64 != allocation {
            return None;
        }
        let mut planes = Vec::new();
        for origin in (0..size as usize).step_by(stride as usize) {
            let bytes = mapping.as_mut_ptr().wrapping_add(origin);
            planes.push(wrap(device, bytes, stride)?);
        }
        Some(Self {
            planes,
            _mapping: mapping,
        })
    }

    pub(crate) fn address(&self, index: usize) -> Option<usize> {
        self.planes.get(index).map(|p| p.as_ptr() as usize)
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
