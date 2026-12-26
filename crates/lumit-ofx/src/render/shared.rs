#![cfg(windows)]
use super::*;
use crate::gpu::{cuda::shared::Mapping, GpuApi, GpuRender};
use std::os::windows::io::OwnedHandle;

pub struct Planes {
    pub handle: OwnedHandle,
    pub size: (u32, u32),
    pub allocation: u64,
    pub stride: u64,
    pub uuid: [u8; 16],
}

pub fn draw(
    plugin: &PluginRef,
    instance: &Instance,
    time: f64,
    token: &EpochToken,
    gpu: GpuRender,
    planes: Planes,
    offsets: &[i32],
) -> Option<u32> {
    let Planes {
        handle,
        size: (w, h),
        allocation,
        stride,
        uuid,
    } = planes;
    if gpu.api != GpuApi::Cuda
        || check(token).is_err()
        || w == 0
        || h == 0
        || w > i32::MAX as u32 / 16
    {
        return None;
    }
    let bounds = RectI::sized(w as i32, i32::try_from(h).ok()?);
    let transition = instance.context() == Context::Transition;
    if offsets.len() > 256 || (transition && !offsets.is_empty()) {
        return None;
    }
    let count = if transition {
        2
    } else {
        1 + offsets.len() as u64
    };
    let size = stride.checked_mul(count + 1)?;
    if stride < u64::from(w).checked_mul(u64::from(h))?.checked_mul(16)?
        || !stride.is_multiple_of(256)
        || size > allocation
    {
        return None;
    }
    let memory = Mapping::open(&handle, uuid, allocation, size)?;
    let plane = |i: u64| {
        Image::external(
            bounds,
            memory.base.checked_add(usize::try_from(i * stride).ok()?)?,
        )
        .ok()
    };
    let mut images = BTreeMap::new();
    if let Some(name) = source_clip(instance.context()) {
        images.insert(name.to_owned(), plane(0)?);
    }
    let mut images_at = BTreeMap::new();
    for (index, offset) in offsets.iter().enumerate() {
        images_at.insert((SOURCE_CLIP.to_owned(), *offset), plane(1 + index as u64)?);
    }
    if transition {
        images.insert(SOURCE_TO_CLIP.to_owned(), plane(1)?);
    }
    images.insert(OUTPUT_CLIP.to_owned(), plane(count)?);
    let request = RenderRequest {
        time,
        bounds,
        order: RowOrder::BottomUp,
        inputs: BTreeMap::new(),
        neighbours: Vec::new(),
        gpu: Some(gpu),
    };
    let (answers, _) = prepared(
        plugin,
        instance,
        &request,
        token,
        &mut |_| Ok(BTreeMap::new()),
        images,
        images_at,
    )
    .ok()?;
    match answers.identity_of.as_deref() {
        Some(SOURCE_TO_CLIP) => Some(1),
        Some(SOURCE_CLIP | SOURCE_FROM_CLIP) => Some(0),
        Some(_) => None,
        None => (!answers.unmultiplied).then_some(count as u32),
    }
}
