use crate::module::ModuleError;
use libloading::Library;
use std::path::{Path, PathBuf};
use vst3::{ComPtr, Steinberg::IPluginFactory};

type Exit = unsafe extern "system" fn() -> bool;
type Factory = unsafe extern "system" fn() -> *mut IPluginFactory;

pub(super) fn payload(bundle: &Path) -> Option<PathBuf> {
    if bundle.is_file() {
        return Some(bundle.to_owned());
    }
    let contents = bundle.join("Contents");
    #[cfg(windows)]
    let dir = contents.join(match std::env::consts::ARCH {
        "x86" => "x86-win",
        "x86_64" => "x86_64-win",
        "aarch64" if !contents.join("arm64-win").is_dir() => "arm64x-win",
        "aarch64" => "arm64-win",
        _ => return None,
    });
    #[cfg(target_os = "macos")]
    let dir = contents.join("MacOS");
    #[cfg(all(unix, not(target_os = "macos")))]
    let dir = contents.join(format!("{}-linux", std::env::consts::ARCH));
    let mut name = bundle.file_stem()?.to_os_string();
    let suffix = if cfg!(windows) {
        ".vst3"
    } else if cfg!(target_os = "macos") {
        ""
    } else {
        ".so"
    };
    name.push(suffix);
    let primary = dir.join(name);
    if primary.is_file() {
        return Some(primary);
    }
    let mut files = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|file| file.path())
        .filter(|path| {
            if !path.is_file() {
                return false;
            }
            if suffix.is_empty() {
                return path.extension().is_none();
            }
            path.extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case(&suffix[1..]))
        });
    let candidate = files.next()?;
    files.next().is_none().then_some(candidate)
}

pub(super) struct Binary {
    exit: Option<Exit>,
    _library: Library,
    #[cfg(target_os = "macos")]
    _bundle: Bundle,
}

impl Binary {
    pub(super) fn load(bundle: &Path) -> Result<(Self, ComPtr<IPluginFactory>), ModuleError> {
        let path = payload(bundle).ok_or(ModuleError::BadPath)?;
        #[cfg(target_os = "macos")]
        let bundle = Bundle::open(bundle)?;
        // SAFETY: the broker owns the loaded code until the factory and every instance have gone.
        let library = unsafe { Library::new(&path) }
            .map_err(|why| ModuleError::NotLoaded(why.to_string()))?;
        #[cfg(all(unix, not(target_os = "macos")))]
        let (library, handle) = {
            let raw = libloading::os::unix::Library::from(library).into_raw();
            // SAFETY: this restores the single owning handle taken immediately above.
            let module = unsafe { libloading::os::unix::Library::from_raw(raw) };
            (Library::from(module), raw)
        };
        #[cfg(target_os = "macos")]
        let handle = bundle.0;
        // SAFETY: VST3 specifies this factory signature on each desktop target.
        let get = unsafe { library.get::<Factory>(b"GetPluginFactory\0") }
            .map(|symbol| *symbol)
            .map_err(|_| ModuleError::NoFactory)?;
        #[cfg(windows)]
        // SAFETY: both optional Windows entry points take no arguments.
        let exit = unsafe {
            if let Ok(start) = library.get::<Exit>(b"InitDll\0") {
                if !start() {
                    return Err(ModuleError::InitRefused);
                }
            }
            library.get::<Exit>(b"ExitDll\0").ok().map(|symbol| *symbol)
        };
        #[cfg(unix)]
        // SAFETY: the first argument is the retained CFBundle on macOS and the live dlopen handle on Linux.
        let exit = unsafe {
            type Entry = unsafe extern "system" fn(*mut std::ffi::c_void) -> bool;
            let (start, stop): (&[u8], &[u8]) = if cfg!(target_os = "macos") {
                (b"bundleEntry\0", b"bundleExit\0")
            } else {
                (b"ModuleEntry\0", b"ModuleExit\0")
            };
            let start = library
                .get::<Entry>(start)
                .map_err(|_| ModuleError::InitRefused)?;
            let stop = library
                .get::<Exit>(stop)
                .map_err(|_| ModuleError::InitRefused)?;
            if !start(handle) {
                return Err(ModuleError::InitRefused);
            }
            Some(*stop)
        };
        let binary = Self {
            exit,
            _library: library,
            #[cfg(target_os = "macos")]
            _bundle: bundle,
        };
        // SAFETY: the initialised module returns one owned reference or a null factory.
        let factory = unsafe { ComPtr::from_raw(get()) }.ok_or(ModuleError::NoFactory)?;
        Ok((binary, factory))
    }
}

impl Drop for Binary {
    fn drop(&mut self) {
        if let Some(exit) = self.exit {
            // SAFETY: only a successful initialisation creates a Binary and its library is still loaded.
            unsafe { exit() };
        }
    }
}

#[cfg(target_os = "macos")]
struct Bundle(*mut std::ffi::c_void);

#[cfg(target_os = "macos")]
impl Bundle {
    fn open(path: &Path) -> Result<Self, ModuleError> {
        use std::os::unix::ffi::OsStrExt;
        extern "C" {
            fn lumit_vst_bundle(bytes: *const u8, len: isize) -> *mut std::ffi::c_void;
        }
        let bytes = path.as_os_str().as_bytes();
        let len = isize::try_from(bytes.len()).map_err(|_| ModuleError::BadPath)?;
        // SAFETY: the URL constructor copies the borrowed bytes and returns a retained bundle.
        let ptr = unsafe { lumit_vst_bundle(bytes.as_ptr(), len) };
        if ptr.is_null() {
            return Err(ModuleError::BadPath);
        }
        Ok(Self(ptr))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Bundle {
    fn drop(&mut self) {
        extern "C" {
            fn lumit_vst_release(bundle: *mut std::ffi::c_void);
        }
        // SAFETY: the sole retained bundle is released after the module exit.
        unsafe { lumit_vst_release(self.0) };
    }
}
