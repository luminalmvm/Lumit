use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

use crate::{
    error::MlError,
    store::{too_large, MOST_UNPACKED},
};

const MOUNT: &str = ".image";

pub(crate) fn take(from: &Path, size: u64, runs: &str, into: &Path) -> Result<(), MlError> {
    let mut file = fs::File::open(from).map_err(invalid)?;
    let held = file.metadata().map_err(invalid)?.len();
    if held != size {
        return Err(invalid(format!(
            "{} is {held} bytes and the manifest says {size}",
            from.display()
        )));
    }
    let mut magic = [0; 4];
    file.read_exact(&mut magic).map_err(invalid)?;
    if &magic == b"PK\x03\x04" {
        let mut zip = zip::ZipArchive::new(file).map_err(invalid)?;
        if zip
            .decompressed_size()
            .is_none_or(|all| all > MOST_UNPACKED.into())
        {
            return Err(too_large(runs));
        }
        zip.extract(into).map_err(invalid)
    } else if cfg!(target_os = "macos") {
        from_image(from, runs, into)
    } else {
        run(Command::new("tar").arg("-xf").arg(from).arg("-C").arg(into))
    }
}

fn from_image(from: &Path, runs: &str, into: &Path) -> Result<(), MlError> {
    let image = into.join(".packed");
    let mount = into.join(MOUNT);
    let top = runs.split('/').next().unwrap_or(runs);
    fs::copy(from, &image).map_err(invalid)?;
    fs::create_dir(&mount).map_err(invalid)?;
    run(Command::new("/usr/bin/hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-noautoopen",
            "-noverify",
            "-readonly",
        ])
        .arg("-mountpoint")
        .arg(&mount)
        .arg(&image))?;
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(mount.join(top))
        .arg(into.join(top)));
    copied.and(detach(&mount))?;
    fs::remove_dir(&mount).map_err(invalid)?;
    fs::remove_file(&image).map_err(invalid)?;
    let app = into.join(top);
    let mark = "com.apple.quarantine";
    let marked = run(Command::new("/usr/bin/xattr").args(["-p", mark]).arg(&app)).is_ok();
    let accepted = || {
        run(Command::new("/usr/sbin/spctl")
            .args(["-a", "-t", "exec"])
            .arg(&app))
    };
    if marked && accepted().is_ok() {
        run(Command::new("/usr/bin/xattr").args(["-dr", mark]).arg(&app))?;
    }
    Ok(())
}

pub(crate) fn clear(staged: &Path) {
    let mount = staged.join(MOUNT);
    if mount.exists() {
        let _ = detach(&mount);
    }
    let _ = fs::remove_dir_all(staged);
}

fn detach(mount: &Path) -> Result<(), MlError> {
    run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-force"])
        .arg(mount))
}

fn run(command: &mut Command) -> Result<(), MlError> {
    let done = command.stdin(Stdio::null()).output().map_err(invalid)?;
    if done.status.success() {
        return Ok(());
    }
    Err(invalid(String::from_utf8_lossy(&done.stderr).trim()))
}

fn invalid(why: impl ToString) -> MlError {
    MlError::Invalid(why.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::{io::Write, path::PathBuf};

    use super::*;
    use crate::{manifest, store, test_support::serially};

    const MANIFEST: &str = r#"{"format":2,"id":"tool","kind":"program","name":"Tool","version":"1",
        "platforms":{"any":{"runs":"app/bin/run","downloads":[
          {"url":"https://example.invalid/tool",
           "sha256":"0000000000000000000000000000000000000000000000000000000000000003",
           "size":SIZE,"unpack":"folder"}]}}}"#;

    fn install(packed: &Path) -> Result<store::Installed, MlError> {
        let size = fs::metadata(packed).unwrap().len().to_string();
        store::install(&MANIFEST.replace("SIZE", &size), &[packed.into()])
    }

    fn zipped(into: &Path, name: &str) -> PathBuf {
        let packed = into.join("tool.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&packed).unwrap());
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for name in ["app/bin/run", "app/deep/data", name] {
            zip.start_file(name, options).unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        packed
    }

    fn packed_here(into: &Path) -> PathBuf {
        let source = into.join("source");
        let zip = fs::File::open(zipped(into, "app/more")).unwrap();
        zip::ZipArchive::new(zip).unwrap().extract(&source).unwrap();
        let packed = into.join("tool");
        if cfg!(target_os = "macos") {
            let image = into.join("tool.dmg");
            run(Command::new("hdiutil")
                .args(["create", "-quiet", "-fs", "HFS+", "-srcfolder"])
                .arg(&source)
                .arg(&image))
            .unwrap();
            fs::rename(image, &packed).unwrap();
            let open = into.join("open");
            fs::create_dir(&open).unwrap();
            run(Command::new("hdiutil")
                .args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"])
                .arg(&open)
                .arg(&packed))
            .unwrap();
        } else {
            run(Command::new("tar")
                .arg("-cJf")
                .arg(&packed)
                .arg("-C")
                .arg(&source)
                .arg("app"))
            .unwrap();
        }
        packed
    }

    #[test]
    fn a_program_installs_whole_from_what_its_makers_publish() {
        let _serial = serially();
        let root = tempfile::tempdir().unwrap();
        let made = tempfile::tempdir().unwrap();
        store::with_dir(Some(root.path().into()));
        let mut packed = vec![zipped(made.path(), "app/more")];
        if !cfg!(windows) {
            packed.push(packed_here(made.path()));
        }
        for packed in packed {
            let program = install(&packed).unwrap().program().unwrap();
            assert_eq!(fs::read(&program).unwrap(), b"app/bin/run");
            assert!(root.path().join("tool/app/deep/data").is_file());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(&program).unwrap().permissions().mode();
                assert_eq!(mode & 0o111, 0o111);
            }
            fs::remove_file(&program).unwrap();
            assert!(store::scan()[0].broken);
            assert_eq!(store::pack("tool").unwrap().program(), None);
            store::remove("tool").unwrap();
        }
        let _ = detach(&made.path().join("open"));
        store::with_dir(None);
    }

    #[test]
    fn a_damaged_or_escaping_archive_installs_nothing() {
        let _serial = serially();
        let root = tempfile::tempdir().unwrap();
        let made = tempfile::tempdir().unwrap();
        let addons = root.path().join("addons");
        store::with_dir(Some(addons.clone()));
        let noise = made.path().join("noise");
        fs::write(&noise, [7; 4096]).unwrap();
        let cut = made.path().join("cut");
        fs::write(&cut, b"PK\x03\x04 and no more").unwrap();
        for packed in [noise, cut, zipped(made.path(), "../../../escaped")] {
            assert!(install(&packed).is_err());
            assert!(!root.path().join("escaped").exists());
            assert!(store::scan().is_empty());
            assert_eq!(fs::read_dir(&addons).unwrap().count(), 0);
        }
        store::with_dir(None);
    }

    #[test]
    fn a_program_must_say_what_it_runs_inside_its_own_folder() {
        let good = MANIFEST.replace("SIZE", "9");
        assert!(manifest::parse(&good).is_ok());
        for (from, to) in [
            ("app/bin/run", ""),
            ("app/bin/run", "../run"),
            ("app/bin/run", "/run"),
            ("app/bin/run", "C:\\\\run"),
            (r#""unpack":"folder""#, r#""unpack":"file","dest":"run""#),
            (r#""kind":"program""#, r#""kind":"runtime""#),
        ] {
            assert!(manifest::parse(&good.replace(from, to)).is_err(), "{to}");
        }
    }
}
