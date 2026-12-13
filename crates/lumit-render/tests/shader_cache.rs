#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_gpu::GpuContext;

#[test]
fn a_corrupt_entry_is_compiled_again() {
    let Ok(ctx) = GpuContext::headless() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    wgpu_hal::dx12::fxc_cache::set_dirs(None, Some(dir.path().to_path_buf()));
    let compile = || {
        let module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(
                    "@group(0) @binding(0) var<storage, read_write> out: array<u32>;
                     @compute @workgroup_size(1) fn main() { out[0] = 7u; }"
                        .into(),
                ),
            });
        ctx.watch_faults();
        let _ = ctx
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            });
        ctx.faults()
    };
    assert_eq!(compile(), None);
    let entry = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let good = std::fs::read(&entry).unwrap();
    let mut bad = good.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    std::fs::write(&entry, &bad).unwrap();
    assert_eq!(compile(), None);
    let again = std::fs::read(&entry).unwrap();
    assert!(again != bad && again[..8] == good[..8]);
}

#[test]
fn a_shipped_entry_is_found_wherever_the_compiler_loads() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let dll = std::path::Path::new(&root).join("System32/d3dcompiler_47.dll");
    let Ok(file) = std::fs::read(dll) else {
        return;
    };
    let at = u32::from_le_bytes(file[0x3c..0x40].try_into().unwrap()) as usize;
    let header = &file[at..at + 120];
    let mut moved = header.to_vec();
    moved[48..56].copy_from_slice(&0x7ff8_1234_0000_u64.to_le_bytes());
    let mut rebuilt = header.to_vec();
    rebuilt[8] ^= 1;
    let identity = wgpu_hal::dx12::fxc_cache::identity;
    assert_eq!(identity(header), identity(&moved));
    assert_ne!(identity(header), identity(&rebuilt));
}

#[test]
#[ignore = "writes the shipped shader cache into LUMIT_SHADER_BAKE"]
fn bake_the_shipped_shader_cache() {
    let dir = std::env::var_os("LUMIT_SHADER_BAKE").expect("LUMIT_SHADER_BAKE names a folder");
    wgpu_hal::dx12::fxc_cache::set_dirs(None, Some(dir.into()));
    let ctx = GpuContext::headless().unwrap();
    ctx.watch_faults();
    std::thread::scope(|s| {
        for kernel in lumit_render::shader_cache::particle_kernels(&ctx) {
            s.spawn(move || kernel(&|| false));
        }
        let ctx = ctx.clone_handle();
        s.spawn(move || {
            let _ = lumit_gpu::ColourEngine::new(&ctx);
            let _ = lumit_gpu::composite::Compositor::new(&ctx);
            let _ = lumit_gpu::fx::FxEngine::new(&ctx);
            let _ = lumit_gpu::scope::ScopeEngine::new(&ctx);
        });
    });
    assert_eq!(ctx.faults(), None);
}
