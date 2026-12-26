use std::path::Path;

use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName};

// Quoted by hand, as an argument is only quoted for Explorer when it holds a
// space, and it splits one that isn't on commas. A Windows path cannot hold a
// quote.
pub(super) fn open_folder(path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer")
        .raw_arg(format!("\"{}\"", path.display()))
        .spawn()
        .map(drop)
        .map_err(Error::from)
}

pub(super) fn select(path: &Path) -> Result<()> {
    let absolute = std::path::absolute(path).map_err(Error::from)?;
    let normal = absolute.to_string_lossy().replace('/', "\\");
    let shell_path = if let Some(remote) = normal.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{remote}")
    } else {
        normal.strip_prefix(r"\\?\").unwrap_or(&normal).to_owned()
    };
    let name = HSTRING::from(shell_path);
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_err() && init != RPC_E_CHANGED_MODE {
            return init.ok();
        }
        let mut item = std::ptr::null_mut();
        let result = SHParseDisplayName(&name, None, &mut item, 0, None)
            .and_then(|()| SHOpenFolderAndSelectItems(item, None, 0));
        if !item.is_null() {
            ILFree(Some(item));
        }
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}
