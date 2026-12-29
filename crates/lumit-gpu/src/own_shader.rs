pub trait OwnShaders {
    fn own_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule;
    fn bounded_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule;
}

fn made(
    device: &wgpu::Device,
    shader: wgpu::ShaderModuleDescriptor<'_>,
    bounds_checks: bool,
) -> wgpu::ShaderModule {
    let checks = wgpu::ShaderRuntimeChecks {
        bounds_checks,
        force_loop_bounding: false,
    };
    // SAFETY: every loop in a shader Lumit ships ends, and bounds are checked except in `bounded_shader`, for entry points that clamp each index they work out. The guards are memory accesses each time on Metal; `custom_shader.rs` keeps both for shaders Lumit didn't write.
    #[allow(unsafe_code)]
    unsafe {
        device.create_shader_module_trusted(shader, checks)
    }
}

impl OwnShaders for wgpu::Device {
    fn own_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule {
        made(self, shader, true)
    }

    fn bounded_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule {
        made(self, shader, false)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::{Path, PathBuf};

    fn files(dir: &Path, kind: &str, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, kind, found);
            } else if path.extension().is_some_and(|e| e == kind) {
                found.push(path);
            }
        }
    }

    #[test]
    fn only_custom_shaders_pay_for_the_loop_guard() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        files(&here.join("src"), "rs", &mut found);
        files(&here.join("../lumit-flow/src"), "rs", &mut found);
        let call = concat!(".create_shader_module", "(");
        let guarded: Vec<_> = found
            .iter()
            .filter(|path| std::fs::read_to_string(path).unwrap().contains(call))
            .map(|path| path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(guarded, ["custom_shader.rs"], "use own_shader instead");
        files(&here.join("../lumit-render/src"), "rs", &mut found);
        let bounded: Vec<_> = found
            .iter()
            .filter(|path| !path.ends_with("own_shader.rs"))
            .filter(|path| {
                let text = std::fs::read_to_string(path).unwrap();
                text.contains("bounded_shader")
            })
            .collect();
        assert!(
            matches!(bounded[..], [path] if path.ends_with("lumit-flow/src/gpu.rs")),
            "{bounded:?}: every index in it has to be clamped first"
        );
    }

    #[test]
    fn no_shader_asks_metal_for_the_first_leading_bit() {
        let mut found = Vec::new();
        files(Path::new(env!("CARGO_MANIFEST_DIR")), "wgsl", &mut found);
        assert!(!found.is_empty());
        for path in found {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(
                !text.contains(concat!("firstLeadingBit", "(")),
                "{}: naga's Metal output reads all ones as no bit, use 31u - countLeadingZeros",
                path.display()
            );
        }
    }
}
