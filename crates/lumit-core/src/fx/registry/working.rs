use super::{EffectDef, Params};
use half::{f16, slice::HalfFloatSliceExt};

pub struct Frame<'a> {
    pub instance: uuid::Uuid,
    pub local: f64,
    pub size: (u32, u32),
    pub params: Params<'a>,
    pub pixels: Vec<f16>,
    pub neighbours: Vec<(i32, Vec<f16>)>,
}

impl Frame<'_> {
    pub(super) fn apply_cpu(
        mut self,
        effect: &(impl EffectDef + ?Sized),
    ) -> Result<Vec<f16>, String> {
        let widen = |pixels: &[f16]| {
            let mut out = vec![0.; pixels.len()];
            pixels.convert_to_f32_slice(&mut out);
            out
        };
        let mut src = widen(&self.pixels);
        let frames: Vec<_> = self
            .neighbours
            .into_iter()
            .map(|(i, f)| (i, widen(&f)))
            .collect();
        let neighbours: Vec<_> = frames.iter().map(|(i, f)| (*i, f.as_slice())).collect();
        effect.apply_cpu_temporal(
            self.instance,
            self.local,
            &mut src,
            self.size.0,
            self.size.1,
            self.params,
            &neighbours,
        );
        if let Some(why) = effect.last_error() {
            return Err(why);
        }
        self.pixels.convert_from_f32_slice(&src);
        Ok(self.pixels)
    }
}

#[cfg(windows)]
pub type SharedHandle = std::os::windows::io::OwnedHandle;
#[cfg(unix)]
pub type SharedHandle = std::os::fd::OwnedFd;
#[cfg(not(any(windows, unix)))]
pub type SharedHandle = ();

pub struct Shared {
    pub handle: std::sync::Arc<SharedHandle>,
    pub allocation: u64,
    pub stride: u64,
    pub size: (u32, u32),
    pub uuid: [u8; 16],
    pub offsets: Vec<i32>,
}

pub enum Operation<'a> {
    Filter {
        instance: uuid::Uuid,
        local: f64,
        params: Params<'a>,
    },
    Transition {
        effect: &'a crate::model::EffectInstance,
        local: f64,
        frame: f64,
        progress: f64,
    },
}

pub trait DevicePass {
    fn render_shared(&self, job: Operation<'_>, planes: &Shared) -> Result<Option<usize>, String>;
}
