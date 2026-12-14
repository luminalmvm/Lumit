pub(super) fn seconds(timeline: bool) -> Option<f64> {
    #[cfg(feature = "media")]
    {
        let (seconds, playing, loaded) = crate::audio::clock_for(timeline);
        (loaded && playing).then_some(seconds)
    }
    #[cfg(not(feature = "media"))]
    {
        let _ = timeline;
        None
    }
}
