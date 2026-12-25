fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "desktop-vulkan")]
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows" | "linux")
    ) {
        build_vulkan()?;
    }
    Ok(())
}

#[cfg(feature = "desktop-vulkan")]
fn build_vulkan() -> Result<(), Box<dyn std::error::Error>> {
    use std::{env, path::PathBuf, process::Command};
    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing Cargo output directory")?);
    let sdk = env::var_os("VULKAN_SDK").map(PathBuf::from);
    let mut compiler = cc::Build::new();
    compiler.cpp(true).std("c++17").files([
        "src/decode/vulkan/convert.cc",
        "src/decode/vulkan/device.cc",
        "src/encode/vulkan.cc",
    ]);
    let windows = env::var("CARGO_CFG_TARGET_OS")? == "windows";
    if windows {
        compiler.flag_if_supported("/EHsc");
    }
    if let Some(include) = env::var_os("FFMPEG_INCLUDE_DIR") {
        compiler.include(include);
    } else if let Some(root) = env::var_os("LUMIT_FFMPEG_DIR") {
        compiler.include(PathBuf::from(root).join("include"));
    }
    if let Some(sdk) = &sdk {
        compiler.include(sdk.join(if windows { "Include" } else { "include" }));
        println!(
            "cargo:rustc-link-search=native={}",
            sdk.join(if windows { "Lib" } else { "lib" }).display()
        );
    }
    for var in [
        "VULKAN_SDK",
        "FFMPEG_INCLUDE_DIR",
        "LUMIT_FFMPEG_DIR",
        "GLSLC",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let shader = "src/decode/vulkan/convert.comp";
    let glslc = env::var_os("GLSLC")
        .map(PathBuf::from)
        .or_else(|| {
            sdk.as_ref().map(|s| {
                s.join(if cfg!(windows) {
                    "Bin/glslc.exe"
                } else {
                    "bin/glslc"
                })
            })
        })
        .unwrap_or_else(|| PathBuf::from("glslc"));
    for (name, define) in [("convert", None), ("convert_deep", Some("-DDEEP"))] {
        let binary = output.join(name).with_extension("spv");
        let status = Command::new(&glslc)
            .args(["-O", "--target-env=vulkan1.1"])
            .args(define)
            .args([shader, "-o"])
            .arg(&binary)
            .status()?;
        if !status.success() {
            return Err(format!("Vulkan colour shader compilation failed ({status})").into());
        }
        let bytes = std::fs::read(&binary)?;
        let (words, tail) = bytes.as_chunks::<4>();
        if words.is_empty() || !tail.is_empty() {
            return Err("Invalid SPIR-V module".into());
        }
        let words: Vec<_> = words
            .iter()
            .map(|w| format!("0x{:08x}u", u32::from_le_bytes(*w)))
            .collect();
        std::fs::write(binary.with_extension("spv.inc"), words.join(", "))?;
    }
    compiler.include(output).try_compile("lumit_vulkan_media")?;
    println!(
        "cargo:rustc-link-lib={}",
        if windows { "vulkan-1" } else { "vulkan" }
    );
    println!("cargo:rerun-if-changed={shader}");
    println!("cargo:rerun-if-changed=src/decode/vulkan/convert.cc");
    println!("cargo:rerun-if-changed=src/decode/vulkan/device.cc");
    println!("cargo:rerun-if-changed=src/encode/vulkan.cc");
    println!("cargo:rerun-if-changed=src/encode/vulkan_copy.hpp");
    Ok(())
}
