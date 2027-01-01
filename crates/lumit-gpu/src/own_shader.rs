pub trait OwnShaders {
    fn own_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule;
}

impl OwnShaders for wgpu::Device {
    fn own_shader(&self, shader: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule {
        let checks = wgpu::ShaderRuntimeChecks {
            force_loop_bounding: false,
            ..wgpu::ShaderRuntimeChecks::checked()
        };
        // SAFETY: bounds are still checked, and every loop in a shader Lumit ships ends. The loop guard is a memory access each time round on Metal; `custom_shader.rs` keeps it for shaders Lumit didn't write.
        #[allow(unsafe_code)]
        unsafe {
            self.create_shader_module_trusted(crate::same_read::with(shader), checks)
        }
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
