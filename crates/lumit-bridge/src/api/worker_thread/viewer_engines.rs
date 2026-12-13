use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[frb(ignore)]
pub(in crate::api) fn prepare_viewer_engines() -> bool {
    let mut pool = ENGINES.lock().unwrap_or_else(|e| e.into_inner());
    if pool.parked.is_some() || !pool.out.is_empty() {
        return true;
    }
    let began = std::time::Instant::now();
    let Ok(engines) = lumit_gpu::engines::SharedGpu::build() else {
        return false;
    };
    pool.built_in = began.elapsed();
    engines.prepare_builtins();
    pool.parked = Some(engines);
    ENGINES_BACK.notify_all();
    true
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn prepare_project_pipelines(
    project: &ProjectReference,
    renderer: &mut HeadlessRenderer,
) {
    let Ok(project) = project.state() else { return };
    let Ok(state) = project.read() else { return };
    let snapshot = state.store.snapshot();
    drop(state);
    renderer.prepare_project_pipelines(&snapshot);
}
