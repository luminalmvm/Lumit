use std::sync::{Mutex, OnceLock};

use super::lens_blur::LensBlurFx;
use crate::{compiling::Compiling, GpuContext};

pub(super) struct LazyLensBlur {
    building: Mutex<Option<Compiling<LensBlurFx>>>,
    ready: OnceLock<LensBlurFx>,
}

impl LazyLensBlur {
    pub(super) fn spawn(ctx: &GpuContext) -> Self {
        let (device, working) = (ctx.device.clone(), ctx.working());
        Self {
            building: Mutex::new(Some(Compiling::start(move || {
                LensBlurFx::new(&device, working)
            }))),
            ready: OnceLock::new(),
        }
    }

    pub(super) fn get_or_init(&self, ctx: &GpuContext) -> &LensBlurFx {
        self.ready.get_or_init(|| {
            self.building
                .lock()
                .ok()
                .and_then(|mut held| held.take())
                .map_or_else(
                    || LensBlurFx::new(&ctx.device, ctx.working()),
                    Compiling::wait,
                )
        })
    }
}
