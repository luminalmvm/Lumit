fn main() -> Result<(), cc::Error> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("native/editor.m")
            .flag("-fobjc-arc")
            .try_compile("lumit_audio_window")?;
    }
    Ok(())
}
