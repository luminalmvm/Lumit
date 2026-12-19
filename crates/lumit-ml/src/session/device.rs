use super::{runtime, MlError, Path, Session};

impl Session {
    pub(crate) fn speech_model<T>(
        mut open: impl FnMut(&'static str) -> Result<T, MlError>,
    ) -> Result<T, MlError> {
        if !runtime::loaded() {
            runtime::load_installed()?;
        }
        if let Some(provider) = runtime::requested()? {
            return open(provider);
        }
        for provider in runtime::devices() {
            if let Ok(model) = open(provider) {
                return Ok(model);
            }
        }
        open(runtime::CPU)
    }

    pub(crate) fn on_device(
        dir: &Path,
        file: &str,
        provider: &'static str,
    ) -> Result<Self, MlError> {
        if provider == runtime::CPU {
            return Self::open_on_cpu(dir, file, 4);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use super::failed;
            let path = super::located(dir, file)?;
            let builder = ort::session::Session::builder()
                .map_err(failed)?
                .with_intra_threads(4)
                .map_err(failed)?
                .with_inter_threads(1)
                .map_err(failed)?
                .with_memory_pattern(false)
                .map_err(failed)?;
            let mut builder = if provider == "CUDA" {
                builder
                    .with_execution_providers([ort::ep::CUDA::default()
                        .with_conv_algorithm_search(ort::ep::cuda::ConvAlgorithmSearch::Heuristic)
                        .with_tf32(false)
                        .build()
                        .error_on_failure()])
                    .map_err(failed)?
            } else {
                let env = ort::environment::Environment::current().map_err(failed)?;
                let library = runtime::provider_file("webgpu").ok_or(MlError::RuntimeMissing)?;
                static REGISTERED: std::sync::OnceLock<
                    Result<ort::ep::ExecutionProviderLibrary, String>,
                > = std::sync::OnceLock::new();
                REGISTERED
                    .get_or_init(|| {
                        env.register_ep_library("WebGpuExecutionProvider", library)
                            .map_err(|e| e.to_string())
                    })
                    .as_ref()
                    .map_err(failed)?;
                let dev = env
                    .devices()
                    .find(|x| x.ep().ok() == Some("WebGpuExecutionProvider"))
                    .ok_or(MlError::RuntimeMissing)?;
                builder
                    .with_devices(
                        [dev],
                        Some(&[(
                            "WebGpuExecutionProvider.dawnBackendType".into(),
                            "Vulkan".into(),
                        )]),
                    )
                    .map_err(failed)?
            };
            let inner = builder.commit_from_file(path).map_err(failed)?;
            Ok(Self { inner, provider })
        }
        #[cfg(target_arch = "wasm32")]
        Err(MlError::RuntimeMissing)
    }
}
