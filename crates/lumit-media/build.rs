fn main() {
    println!("cargo:rustc-check-cfg=cfg(lumit_ffmpeg_vulkan)");
    #[cfg(all(windows, feature = "vulkan-video"))]
    vulkan();
}

#[cfg(all(windows, feature = "vulkan-video"))]
fn vulkan() {
    use std::{env, path::PathBuf};
    for var in [
        "FFMPEG_INCLUDE_DIR",
        "VULKAN_SDK",
        "VULKAN_HEADERS_INCLUDE_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    println!("cargo:rerun-if-changed=src/decode/video.c");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_POINTER_WIDTH").as_deref() != Ok("64")
    {
        return;
    }
    let ffmpeg = env::var_os("FFMPEG_INCLUDE_DIR").map(PathBuf::from);
    let headers = env::var_os("VULKAN_HEADERS_INCLUDE_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("VULKAN_SDK").map(|s| PathBuf::from(s).join("Include")));
    let (Some(ffmpeg), Some(headers)) = (ffmpeg, headers) else {
        return;
    };
    for header in [
        ffmpeg.join("libavutil/hwcontext_vulkan.h"),
        headers.join("vulkan/vulkan.h"),
    ] {
        println!("cargo:rerun-if-changed={}", header.display());
        if !header.is_file() {
            return;
        }
    }
    if cc::Build::new()
        .file("src/decode/video.c")
        .include(ffmpeg)
        .include(headers)
        .flag_if_supported("/std:c11")
        .flag_if_supported("/wd4996")
        .flag_if_supported("-Wno-deprecated-declarations")
        .try_compile("lumit_video")
        .is_ok()
    {
        println!("cargo:rustc-cfg=lumit_ffmpeg_vulkan");
    }
}
