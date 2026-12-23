#[cfg(target_os = "macos")]
pub(crate) fn sync(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all().or_else(|_| Ok(rustix::fs::fsync(file)?))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn sync(file: &lumit_ingress::files::Writer) -> std::io::Result<()> {
    file.sync_all()
}

#[cfg(unix)]
pub(crate) fn keep_marks(old: &std::path::Path, new: &std::path::Path) {
    if let Ok(meta) = std::fs::metadata(old) {
        #[cfg(target_os = "macos")]
        let _ = copy_attributes(old, new);
        let _ = std::fs::set_permissions(new, meta.permissions());
    }
}

#[cfg(target_os = "macos")]
fn copy_attributes(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    use rustix::fs::{getxattr, listxattr, setxattr, XattrFlags};
    let mut names = vec![0_u8; listxattr(old, &mut [0_u8; 0])?];
    let len = listxattr(old, &mut names[..])?;
    for name in names[..len].split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let mut value = vec![0_u8; getxattr(old, name, &mut [0_u8; 0])?];
        let len = getxattr(old, name, &mut value[..])?;
        let _ = setxattr(new, name, &value[..len], XattrFlags::empty());
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_disk_that_refuses_a_full_sync_still_saves() {
        let file = std::fs::File::create("/dev/null").unwrap();
        assert!(file.sync_all().is_err());
        super::sync(&file).unwrap();
    }

    #[test]
    fn a_save_keeps_the_files_tags_and_permissions() {
        use rustix::fs::{getxattr, setxattr, XattrFlags};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        let doc = lumit_core::model::Document::new();
        crate::save(&doc, &path).unwrap();
        let tag = "com.apple.metadata:_kMDItemUserTags";
        setxattr(&path, tag, b"Red\n6", XattrFlags::empty()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o664)).unwrap();
        crate::save(&doc, &path).unwrap();
        let mut value = [0_u8; 16];
        let len = getxattr(&path, tag, &mut value[..]).unwrap();
        assert_eq!(&value[..len], b"Red\n6");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o664);
        assert!(
            std::fs::metadata(&path)
                .unwrap()
                .modified()
                .unwrap()
                .elapsed()
                .unwrap()
                .as_secs()
                < 60
        );
    }
}
