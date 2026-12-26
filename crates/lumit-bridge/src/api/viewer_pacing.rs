pub struct BridgeViewerPacing {
    pub latest: u64,
    pub interval_micros: Option<u64>,
    pub peak_micros: u64,
}

pub fn viewer_frame_pacing(token: u64, after: Option<u64>) -> Option<BridgeViewerPacing> {
    #[cfg(all(
        feature = "desktop-vulkan",
        any(target_os = "linux", target_os = "windows")
    ))]
    {
        let pacing = lumit_render::vulkan_viewer::frame_pacing(token, after)?;
        Some(BridgeViewerPacing {
            latest: pacing.latest,
            interval_micros: pacing.interval_micros,
            peak_micros: pacing.peak_micros,
        })
    }
    #[cfg(not(all(
        feature = "desktop-vulkan",
        any(target_os = "linux", target_os = "windows")
    )))]
    {
        let _ = (token, after);
        None
    }
}
