use super::*;

#[test]
fn a_spec_the_format_cannot_honour_is_refused() {
    use lumit_media::encode::ImageFormat;
    let base = spec(ExportFormat::Video(VideoCodec::H264), 320, 240);
    base.check().expect("the plain case runs");

    let deep = ExportSpec {
        depth: BitDepth::Sixteen,
        ..base.clone()
    };
    assert!(deep.check().is_err(), "mp4 cannot carry 16-bit");

    let transparent = ExportSpec {
        channels: Channels::RgbAlpha,
        ..base.clone()
    };
    assert!(transparent.check().is_err(), "mp4 cannot carry alpha");

    let stills = ExportSpec {
        format: ExportFormat::Images(ImageFormat::Png),
        depth: BitDepth::Sixteen,
        channels: Channels::RgbAlpha,
        ..base.clone()
    };
    stills.check().expect("a PNG carries both");

    let ocio = ExportSpec {
        colour_space: ColourSpace::Ocio("ACES - ACEScg".into()),
        ..base
    };
    assert!(ocio.check().is_err());
    assert!(ColourSpace::SrgbRec709.is_available());
    assert!(!ColourSpace::Ocio("anything".into()).is_available());
}
