use super::*;
use crate::gpu::{
    shared::{Mapping, SharedHandle},
    GpuRender,
};
use crate::ipc::proto::{SharedMiss, SharedPlane};

pub struct Planes {
    pub handle: SharedHandle,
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
) -> Result<SharedPlane, SharedMiss> {
    let incompatible = || SharedMiss::Incompatible;
    let Planes {
        handle,
        size: (w, h),
        allocation,
        stride,
        uuid,
    } = planes;
    if check(token).is_err() || w == 0 || h == 0 || w > i32::MAX as u32 / 16 {
        return Err(incompatible());
    }
    let bounds = RectI::sized(w as i32, i32::try_from(h).map_err(|_| incompatible())?);
    let transition = instance.context() == Context::Transition;
    if offsets.len() > 256 || (transition && !offsets.is_empty()) {
        return Err(incompatible());
    }
    let count = if transition {
        2
    } else {
        1 + offsets.len() as u64
    };
    let size = stride.checked_mul(count + 1).ok_or_else(incompatible)?;
    if stride < u64::from(w) * u64::from(h) * 16 || !stride.is_multiple_of(256) || size > allocation
    {
        return Err(incompatible());
    }
    let memory =
        Mapping::open(gpu.api, handle, uuid, allocation, size, stride).ok_or(SharedMiss::Import)?;
    let plane = |i: u64| {
        Image::external(bounds, memory.address(i, stride).ok_or_else(incompatible)?)
            .map_err(|_| incompatible())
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
    .map_err(|_| SharedMiss::Render)?;
    let index = match answers.identity_of.as_deref() {
        Some(SOURCE_TO_CLIP) => 1,
        Some(SOURCE_CLIP | SOURCE_FROM_CLIP) if answers.identity_key == Some(time_key(time)) => 0,
        Some(SOURCE_CLIP | SOURCE_FROM_CLIP) => offsets
            .iter()
            .rposition(|offset| Some(time_key(time + f64::from(*offset))) == answers.identity_key)
            .map_or(0, |index| 1 + index as u32),
        Some(_) => return Err(incompatible()),
        None if answers.unmultiplied => return Err(SharedMiss::StraightAlpha),
        None => count as u32,
    };
    Ok(SharedPlane {
        index,
        api: gpu.api,
        virtual_mapping: memory.release().ok_or(SharedMiss::Import)?,
    })
}
