use super::{runtime, MlError, Path, Session};

impl Session {
    pub(crate) fn on_device(
        dir: &Path,
        file: &str,
        device: runtime::Device,
    ) -> Result<Self, MlError> {
        Self::open_graph(dir, file, device, false)
    }

    pub(crate) fn growing_decoder(
        dir: &Path,
        file: &str,
        device: runtime::Device,
    ) -> Result<Self, MlError> {
        Self::open_graph(dir, file, device, true)
    }

    fn open_graph(
        dir: &Path,
        file: &str,
        device: runtime::Device,
        growing_cache: bool,
    ) -> Result<Self, MlError> {
        if device == runtime::Device::Cpu {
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
            let mut builder = match device {
                #[cfg(windows)]
                runtime::Device::DirectMl => builder
                    .with_parallel_execution(false)
                    .map_err(failed)?
                    .with_execution_providers([ort::ep::DirectML::default()
                        .build()
                        .error_on_failure()])
                    .map_err(failed)?,
                #[cfg(target_os = "macos")]
                runtime::Device::CoreMl => builder
                    .with_execution_providers([ort::ep::CoreML::default()
                        .build()
                        .error_on_failure()])
                    .map_err(failed)?,
                runtime::Device::Cuda => {
                    #[cfg(target_os = "linux")]
                    preload_cuda()?;
                    builder
                        .with_execution_providers([ort::ep::CUDA::default()
                            .with_arena_extend_strategy(if growing_cache {
                                ort::ep::ArenaExtendStrategy::NextPowerOfTwo
                            } else {
                                ort::ep::ArenaExtendStrategy::SameAsRequested
                            })
                            .with_conv_algorithm_search(
                                ort::ep::cuda::ConvAlgorithmSearch::Heuristic,
                            )
                            .with_tf32(false)
                            .build()
                            .error_on_failure()])
                        .map_err(failed)?
                }
                runtime::Device::Vulkan => {
                    let env = ort::environment::Environment::current().map_err(failed)?;
                    let library =
                        runtime::provider_file("webgpu").ok_or(MlError::RuntimeMissing)?;
                    static REGISTERED: std::sync::OnceLock<
                        Result<ort::ep::ExecutionProviderLibrary, String>,
                    > = std::sync::OnceLock::new();
                    REGISTERED
                        .get_or_init(|| {
                            #[cfg(windows)]
                            if let Some(root) = std::env::var_os("SystemRoot") {
                                let loader = Path::new(&root).join("System32/vulkan-1.dll");
                                if loader.is_absolute() && loader.is_file() {
                                    ort::util::preload_dylib(loader).map_err(|e| e.to_string())?;
                                }
                            }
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
                }
                _ => return Err(MlError::RuntimeMissing),
            };
            let inner = builder.commit_from_file(path).map_err(failed)?;
            Ok(Self { inner, device })
        }
        #[cfg(target_arch = "wasm32")]
        Err(MlError::RuntimeMissing)
    }
}

#[cfg(target_os = "linux")]
fn preload_cuda() -> Result<(), MlError> {
    static READY: std::sync::OnceLock<Result<(), MlError>> = std::sync::OnceLock::new();
    READY
        .get_or_init(|| {
            let path = runtime::provider_file("cuda").ok_or(MlError::RuntimeMissing)?;
            let folder = path.parent().ok_or(MlError::RuntimeMissing)?;
            for name in [
                "libnvJitLink.so.12",
                "libnvrtc.so.12",
                "libcudart.so.12",
                "libcublasLt.so.12",
                "libcublas.so.12",
                "libcurand.so.10",
                "libcufft.so.11",
                "libcudnn.so.9",
            ] {
                let lib = folder.join(name);
                if lib.is_file() {
                    ort::util::preload_dylib(lib).map_err(super::failed)?;
                }
            }
            Ok(())
        })
        .clone()
}
