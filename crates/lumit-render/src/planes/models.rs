use super::*;

impl PlaneFailure {
    fn of(e: &lumit_ml::error::MlError) -> Self {
        use lumit_ml::error::MlError as E;
        match e {
            E::RuntimeMissing | E::RuntimeInUse => PlaneFailure::RuntimeMissing,
            E::RuntimeFailed(_) => PlaneFailure::RuntimeFailed,
            E::PackMissing(_) | E::NotInstalled => PlaneFailure::PackMissing,
            E::Cancelled => PlaneFailure::Cancelled,
            E::PackUnreadable | E::Invalid(_) | E::Busy | E::ModelFailed(_) | E::ShapeMismatch => {
                PlaneFailure::ModelFailed
            }
        }
    }
}
struct DepthModel(lumit_ml::depth::Depth);

impl PlaneModel for DepthModel {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure> {
        let plane = self.0.run(rgba, w, h).map_err(|e| PlaneFailure::of(&e))?;
        let mut data = Vec::with_capacity(plane.data.len() * 2);
        for value in &plane.data {
            data.extend_from_slice(&value.to_le_bytes());
        }
        Ok(PlaneOut {
            width: plane.width,
            height: plane.height,
            kind: PlaneKind::Depth,
            data,
        })
    }

    fn made_with(&self) -> String {
        made_with(self.0.provider(), self.0.pack(), self.0.identity())
    }
}

struct MatteModel(lumit_ml::matte::Matte);

impl PlaneModel for MatteModel {
    fn run(&mut self, rgba: &[u8], w: u32, h: u32) -> Result<PlaneOut, PlaneFailure> {
        let coverage = self.0.run(rgba, w, h).map_err(|e| PlaneFailure::of(&e))?;
        Ok(PlaneOut {
            width: coverage.width,
            height: coverage.height,
            kind: PlaneKind::Matte,
            data: coverage.data,
        })
    }

    fn made_with(&self) -> String {
        made_with(self.0.provider(), self.0.pack(), self.0.identity())
    }
}

fn made_with(provider: &str, pack: &str, identity: [u8; 32]) -> String {
    let runtime = match lumit_ml::runtime::status() {
        lumit_ml::runtime::RuntimeStatus::Loaded { version, .. } => version,
        _ => String::new(),
    };
    let hash: String = identity.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{provider}; {pack}; {hash}; ONNX Runtime {runtime}")
}

pub(super) fn matte_arch(index: u32) -> lumit_ml::matte::MatteArch {
    match index {
        1 => lumit_ml::matte::MatteArch::Birefnet,
        _ => lumit_ml::matte::MatteArch::Rvm,
    }
}

pub(super) fn depth_family(index: u32) -> lumit_ml::depth::DepthFamily {
    match index {
        1 => lumit_ml::depth::DepthFamily::Pro,
        _ => lumit_ml::depth::DepthFamily::Anything,
    }
}

fn matte_detail(index: u32) -> lumit_ml::tensor::Detail {
    match index {
        1 => lumit_ml::tensor::Detail::FullBody,
        _ => lumit_ml::tensor::Detail::Portrait,
    }
}

pub(super) fn open_model(settings: PlaneSettings) -> Result<Box<dyn PlaneModel>, PlaneFailure> {
    match settings.task {
        PlaneTask::Depth => lumit_ml::depth::Depth::open(depth_family(settings.arch))
            .map(|model| Box::new(DepthModel(model)) as Box<dyn PlaneModel>)
            .map_err(|e| PlaneFailure::of(&e)),
        PlaneTask::Matte => lumit_ml::matte::Matte::open(
            matte_arch(settings.arch),
            matte_detail(settings.downsample),
        )
        .map(|model| Box::new(MatteModel(model)) as Box<dyn PlaneModel>)
        .map_err(|e| PlaneFailure::of(&e)),
    }
}
