use super::{ffi, VideoCodec};

pub(super) fn encoder_candidates(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &[
            "h264_nvenc",
            "h264_amf",
            "h264_qsv",
            "h264_vaapi",
            "libx264",
        ],
        VideoCodec::Hevc => &[
            "hevc_nvenc",
            "hevc_amf",
            "hevc_qsv",
            "hevc_vaapi",
            "libx265",
        ],
        VideoCodec::Vp9 => &["libvpx-vp9"],
        VideoCodec::QtAnimation => &["qtrle"],
        c if c.any_size() => &["hap"],
        _ => &["prores_ks"],
    }
}

pub(super) fn pick_first_working<'a>(
    candidates: &[&'a str],
    mut works: impl FnMut(&'a str) -> bool,
) -> Option<&'a str> {
    candidates.iter().copied().find(|name| works(name))
}

pub(super) fn pix_fmt_for(codec: VideoCodec, encoder: &str) -> i32 {
    match codec {
        VideoCodec::Vp9 => ffi::AV_PIX_FMT_YUVA420P,
        VideoCodec::QtAnimation => ffi::AV_PIX_FMT_ARGB,
        c if c.any_size() => ffi::AV_PIX_FMT_RGBA,
        c if c.has_alpha() => ffi::AV_PIX_FMT_YUVA444P10LE,
        c if c.is_prores() => ffi::AV_PIX_FMT_YUV422P10LE,
        _ if encoder.ends_with("_qsv") || encoder.ends_with("_vaapi") => ffi::AV_PIX_FMT_NV12,
        _ => ffi::AV_PIX_FMT_YUV420P,
    }
}

pub(super) fn encoder_label(encoder: &str) -> &'static str {
    match encoder {
        "h264_nvenc" | "hevc_nvenc" => "NVENC",
        "h264_vulkan" | "hevc_vulkan" => "Vulkan Video",
        "h264_amf" | "hevc_amf" => "AMD AMF",
        "h264_qsv" | "hevc_qsv" => "Intel Quick Sync",
        "h264_vaapi" | "hevc_vaapi" => "VAAPI",
        "libx264" => "software x264",
        "libx265" => "software x265",
        "prores_ks" => "software ProRes",
        "libvpx-vp9" => "software VP9",
        "qtrle" => "software Animation",
        "hap" => "software HAP",
        _ => "software",
    }
}
