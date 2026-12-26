use std::io;
use std::path::{Path, PathBuf};

pub fn bundle(root: &Path, library: &Path) -> io::Result<PathBuf> {
    let path = root.join("lumit-test.vst3");
    let contents = path.join("Contents");
    let arch = std::env::consts::ARCH;
    let (directory, name) = if cfg!(windows) {
        let name = if arch == "aarch64" { "arm64" } else { arch };
        (format!("{name}-win"), "lumit-test.vst3")
    } else if cfg!(target_os = "macos") {
        ("MacOS".into(), "lumit-test")
    } else {
        (format!("{arch}-linux"), "lumit-test.so")
    };
    let folder = contents.join(directory);
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join("000-index.txt"), b"fixture")?;
    std::fs::copy(library, folder.join(name))?;
    if cfg!(target_os = "macos") {
        std::fs::write(
            contents.join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>lumit-test</string>
<key>CFBundleIdentifier</key><string>com.lumit.aplug.testplug</string>
<key>CFBundlePackageType</key><string>BNDL</string>
</dict></plist>"#,
        )?;
    }
    Ok(path)
}
