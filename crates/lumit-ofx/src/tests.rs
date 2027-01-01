use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::mem::{offset_of, size_of};
use std::path::{Path, PathBuf};

use lumit_core::fx::schema::EffectSchema;

use half::f16;
use lumit_eval::epoch::Epoch;

use crate::bundle::{scan_dir, Bundle, BUNDLE_ARCH_DIR};
use crate::describe::{describe_bundle, Context, DescribedPlugin, ScanReport};
use crate::ffi::{
    actions, prop_keys as keys, OfxHost, OfxMemorySuiteV1, OfxMessageSuiteV1, OfxPlugin,
    OfxPropertySuiteV1,
};
use crate::handles::Handle;
use crate::host::{dump, host, host_props_handle, state};
use crate::image::{Frame16, Image, RowOrder};
use crate::instance::{Instance, ParamSnapshot, ThreadSafety};
use crate::props::{PropValue, PropertySet};
use crate::quirks::QuirksTable;
use crate::render::{RenderError, RenderRequest, Rendered};
use crate::status::Status;
use crate::suites::{memory, multi_thread, property};

mod expected_properties;
mod file_rows;
mod held_frame;
mod hidden_rows;
mod plugin_window;
mod settle_later;

fn a_live_property_set() -> *mut c_void {
    let mut set = PropertySet::new();
    set.seed("OfxTestInt", PropValue::int(11));
    set.seed("OfxTestDouble", PropValue::double(0.5));
    if let Ok(text) = PropValue::string("hello") {
        set.seed("OfxTestString", text);
    }
    set.seed("OfxTestPointer", PropValue::Pointer(vec![0]));
    let mut state = state();
    match state.props.insert(set) {
        Ok(handle) => handle.as_ptr(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[test]
fn the_property_suite_reads_and_writes_through_c() {
    let handle = a_live_property_set();
    let suite = &property::SUITE;
    let mut int_out: c_int = 0;
    let mut string_out: *mut c_char = std::ptr::null_mut();

    // SAFETY: a live handle and valid out-parameters.
    unsafe {
        assert_eq!(
            (suite.prop_set_int)(handle, c"OfxTestInt".as_ptr(), 0, 42),
            Status::Ok.code()
        );
        assert_eq!(
            (suite.prop_get_int)(handle, c"OfxTestInt".as_ptr(), 0, &raw mut int_out),
            Status::Ok.code()
        );
        assert_eq!(int_out, 42);

        assert_eq!(
            (suite.prop_get_int)(handle, c"OfxTestDouble".as_ptr(), 0, &raw mut int_out),
            Status::ErrValue.code()
        );

        assert_eq!(
            (suite.prop_get_int)(handle, c"OfxTestAbsent".as_ptr(), 0, &raw mut int_out),
            Status::ErrUnknown.code()
        );

        assert_eq!(
            (suite.prop_get_int)(handle, std::ptr::null(), 0, &raw mut int_out),
            Status::ErrValue.code()
        );
        assert_eq!(
            (suite.prop_get_int)(handle, c"OfxTestInt".as_ptr(), 0, std::ptr::null_mut()),
            Status::ErrValue.code()
        );

        assert_eq!(
            (suite.prop_get_int)(handle, c"OfxTestInt".as_ptr(), -1, &raw mut int_out),
            Status::ErrBadIndex.code()
        );

        assert_eq!(
            (suite.prop_get_string)(handle, c"OfxTestString".as_ptr(), 0, &raw mut string_out),
            Status::Ok.code()
        );
        assert!(!string_out.is_null());
        assert_eq!(CStr::from_ptr(string_out).to_bytes(), b"hello");
    }
}

#[test]
fn the_host_property_table_says_only_true_things() {
    let _name = host_name_lock();
    let handle = host_props_handle().expect("the host has its own property set");
    let state = state();
    let set = state.props.get(handle).expect("the host set is live");

    // Flipping SupportsTiles or TemporalClipAccess breaks plugins.
    let expected = format!(
        "\
OfxImageEffectHostPropIsBackground = 0
OfxImageEffectHostPropNativeOrigin = \"OfxImageEffectHostPropNativeOriginBottomLeft\"
OfxImageEffectInstancePropSequentialRender = 0
OfxImageEffectPropCudaRenderSupported = \"false\"
OfxImageEffectPropCudaStreamSupported = \"false\"
OfxImageEffectPropMetalRenderSupported = \"false\"
OfxImageEffectPropMultipleClipDepths = 0
OfxImageEffectPropOpenCLRenderSupported = \"false\"
OfxImageEffectPropOpenGLRenderSupported = \"false\"
OfxImageEffectPropRenderQualityDraft = 0
OfxImageEffectPropSetableFielding = 0
OfxImageEffectPropSetableFrameRate = 0
OfxImageEffectPropSupportedComponents = \"OfxImageComponentRGBA\"
OfxImageEffectPropSupportedContexts = \"OfxImageEffectContextFilter\", \
\"OfxImageEffectContextGeneral\", \"OfxImageEffectContextGenerator\", \
\"OfxImageEffectContextTransition\"
OfxImageEffectPropSupportedPixelDepths = \"OfxBitDepthFloat\"
OfxImageEffectPropSupportsMultiResolution = 0
OfxImageEffectPropSupportsMultipleClipPARs = 0
OfxImageEffectPropSupportsOverlays = 0
OfxImageEffectPropSupportsTiles = 0
OfxImageEffectPropTemporalClipAccess = 1
OfxParamHostPropMaxPages = 0
OfxParamHostPropMaxParameters = -1
OfxParamHostPropPageRowColumnCount = 0, 0
OfxParamHostPropSupportsBooleanAnimation = 1
OfxParamHostPropSupportsChoiceAnimation = 0
OfxParamHostPropSupportsCustomAnimation = 0
OfxParamHostPropSupportsCustomInteract = 0
OfxParamHostPropSupportsParametricAnimation = 0
OfxParamHostPropSupportsStrChoiceAnimation = 0
OfxParamHostPropSupportsStringAnimation = 0
OfxPropAPIVersion = 1, 4
OfxPropHostOSHandle = 0x0
OfxPropLabel = \"Lumit\"
OfxPropName = \"com.lumitlab.Lumit\"
OfxPropType = \"OfxTypeImageEffectHost\"
OfxPropVersion = {version_numbers}
OfxPropVersionLabel = \"{version}\"
",
        version = env!("CARGO_PKG_VERSION"),
        version_numbers = env!("CARGO_PKG_VERSION").replace('.', ", "),
    );

    assert_eq!(dump(set), expected);
}

#[test]
fn fetch_suite_answers_for_what_exists_and_null_for_what_does_not() {
    // SAFETY: the host struct is built once and lives for the process.
    let host = unsafe { &*host() };
    let fetch = host.fetch_suite.expect("the host has a fetchSuite");

    let ask = |name: &CStr, version: c_int| {
        // SAFETY: the host's own function, given a string that outlives it.
        unsafe { fetch(host.host, name.as_ptr(), version) }
    };

    assert!(!ask(c"OfxPropertySuite", 1).is_null());
    assert!(!ask(c"OfxMemorySuite", 1).is_null());
    assert!(!ask(c"OfxMessageSuite", 1).is_null());

    assert!(!ask(c"OfxImageEffectSuite", 1).is_null());
    assert!(!ask(c"OfxParameterSuite", 1).is_null());
    assert!(!ask(c"OfxMultiThreadSuite", 1).is_null());

    // Served so the stock support library will describe at all; there is
    // never an interact for it to act on. And the message suite's
    // second version, which HitFilm will not load without.
    assert!(!ask(c"OfxInteractSuite", 1).is_null());
    assert!(!ask(c"OfxMessageSuite", 2).is_null());

    assert!(ask(c"OfxPropertySuite", 2).is_null());
    assert!(ask(c"OfxPropertySuite", 0).is_null());

    // And a plugin that asks for nothing at all gets nothing at all.
    // SAFETY: as above; a null name is a case the host must survive.
    assert!(unsafe { fetch(host.host, std::ptr::null(), 1) }.is_null());
}

#[test]
fn the_memory_suite_gives_back_only_what_it_gave_out() {
    let suite = &memory::SUITE;
    let mut block: *mut c_void = std::ptr::null_mut();

    // SAFETY: valid out-parameter; the block is freed below.
    unsafe {
        assert_eq!(
            (suite.memory_alloc)(std::ptr::null_mut(), 1024, &raw mut block),
            Status::Ok.code()
        );
        assert!(!block.is_null());

        assert_eq!(
            (suite.memory_free)(0xdead_beef_usize as *mut c_void),
            Status::ErrBadHandle.code()
        );
        assert_eq!(
            (suite.memory_free)(std::ptr::null_mut()),
            Status::ErrBadHandle.code()
        );

        assert_eq!((suite.memory_free)(block), Status::Ok.code());
        assert_eq!((suite.memory_free)(block), Status::ErrBadHandle.code());

        assert_eq!(
            (suite.memory_alloc)(std::ptr::null_mut(), 0, &raw mut block),
            Status::Ok.code()
        );
        assert!(!block.is_null());
        assert_eq!((suite.memory_free)(block), Status::Ok.code());

        assert_eq!(
            (suite.memory_alloc)(std::ptr::null_mut(), 16, std::ptr::null_mut()),
            Status::ErrValue.code()
        );
    }
}

#[test]
fn a_plugin_may_not_allocate_past_its_ceiling() {
    let suite = &memory::SUITE;
    let mut block: *mut c_void = std::ptr::null_mut();

    // SAFETY: a valid out-parameter throughout; every block that is handed out
    // is freed before the test ends.
    unsafe {
        let before = memory::plugin_bytes_live();

        assert_eq!(
            (suite.memory_alloc)(
                std::ptr::null_mut(),
                memory::MAX_PLUGIN_BYTES.saturating_add(1),
                &raw mut block
            ),
            Status::ErrMemory.code()
        );
        assert_eq!(
            (suite.memory_alloc)(std::ptr::null_mut(), usize::MAX, &raw mut block),
            Status::ErrMemory.code()
        );
        assert_eq!(memory::plugin_bytes_live(), before);

        assert_eq!(
            (suite.memory_alloc)(std::ptr::null_mut(), 4096, &raw mut block),
            Status::Ok.code()
        );
        assert_eq!(memory::plugin_bytes_live(), before + 4096);
        assert_eq!((suite.memory_free)(block), Status::Ok.code());
        assert_eq!(memory::plugin_bytes_live(), before);
    }
}

#[test]
fn an_absurd_fan_out_is_refused_rather_than_run() {
    let suite = &multi_thread::SUITE;
    unsafe extern "C" fn never(_index: c_uint, _count: c_uint, _arg: *mut c_void) {
        // Reached only if the ceiling stopped working, and a test that fails
        // by hanging is a test nobody can read. Do nothing.
    }

    // SAFETY: a real function pointer of the declared signature and a null
    // custom argument, which the host never follows.
    unsafe {
        assert_eq!(
            (suite.multi_thread)(never, 0, std::ptr::null_mut()),
            Status::ErrValue.code(),
            "no threads at all is still a value error"
        );
        assert_eq!(
            (suite.multi_thread)(never, u32::MAX, std::ptr::null_mut()),
            Status::ErrValue.code(),
            "four billion threads must be refused, not queued"
        );
    }
}

/// The shipped table presents Lumit to Red Giant Universe as DaVinci Resolve,
/// because Universe reads `kOfxPropName` in `describeInContext` and answers
/// `kOfxStatErrMissingHostFeature` to every host but a handful.
#[test]
fn the_shipped_quirks_file_presents_the_host_to_universe_as_resolve() {
    let table = QuirksTable::shipped();
    assert_eq!(
        table
            .for_plugin("com.redgiantsoftware.Universe_Glow_Glow_OFX", 3)
            .present_as
            .as_deref(),
        Some("DaVinciResolve")
    );
    assert_eq!(
        table.for_plugin("com.redgiant.MBFilm.ofx", 5).present_as,
        None,
        "Magic Bullet takes Lumit's own name"
    );
}

#[test]
fn the_c_structs_are_laid_out_as_c_lays_them_out() {
    let pointer = size_of::<*const c_void>();

    assert_eq!(size_of::<OfxHost>(), 2 * pointer);
    assert_eq!(offset_of!(OfxHost, host), 0);
    assert_eq!(offset_of!(OfxHost, fetch_suite), pointer);

    // Two pointers, an int, two unsigned ints and two function pointers, with
    // the padding a C compiler would insert after the first int.
    assert_eq!(size_of::<OfxPlugin>(), 6 * pointer);
    assert_eq!(offset_of!(OfxPlugin, plugin_api), 0);
    assert_eq!(offset_of!(OfxPlugin, api_version), pointer);
    assert_eq!(offset_of!(OfxPlugin, plugin_identifier), 2 * pointer);
    assert_eq!(offset_of!(OfxPlugin, plugin_version_major), 3 * pointer);
    assert_eq!(
        offset_of!(OfxPlugin, plugin_version_minor),
        3 * pointer + size_of::<u32>()
    );
    assert_eq!(offset_of!(OfxPlugin, set_host), 4 * pointer);
    assert_eq!(offset_of!(OfxPlugin, main_entry), 5 * pointer);

    // Eighteen function pointers, in the order the header declares them: the
    // order is the ABI, so the last one's offset is the whole assertion.
    assert_eq!(size_of::<OfxPropertySuiteV1>(), 18 * pointer);
    assert_eq!(offset_of!(OfxPropertySuiteV1, prop_set_pointer), 0);
    assert_eq!(offset_of!(OfxPropertySuiteV1, prop_set_int), 3 * pointer);
    assert_eq!(
        offset_of!(OfxPropertySuiteV1, prop_get_pointer),
        8 * pointer
    );
    assert_eq!(offset_of!(OfxPropertySuiteV1, prop_reset), 16 * pointer);
    assert_eq!(
        offset_of!(OfxPropertySuiteV1, prop_get_dimension),
        17 * pointer
    );

    assert_eq!(size_of::<OfxMemorySuiteV1>(), 2 * pointer);
    assert_eq!(offset_of!(OfxMemorySuiteV1, memory_free), pointer);
    assert_eq!(size_of::<OfxMessageSuiteV1>(), pointer);
}

fn test_plugin_file_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "lumit_ofx_testplug.dll"
    } else if cfg!(target_os = "macos") {
        "liblumit_ofx_testplug.dylib"
    } else {
        "liblumit_ofx_testplug.so"
    }
}

fn test_plugin() -> Option<PathBuf> {
    let name = test_plugin_file_name();
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    for _ in 0..3 {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        let in_deps = dir.join("deps").join(name);
        if in_deps.is_file() {
            return Some(in_deps);
        }
        dir = dir.parent()?;
    }
    None
}

fn a_bundle_in(root: &Path) -> Option<PathBuf> {
    let source = test_plugin()?;
    let contents = root.join("Test.ofx.bundle").join("Contents");
    let dir = contents.join(BUNDLE_ARCH_DIR);
    std::fs::create_dir_all(&dir).ok()?;
    let binary = dir.join("test.ofx");
    std::fs::copy(&source, &binary).ok()?;
    Some(binary)
}

fn skipped(test: &str) {
    eprintln!(
        "{test}: skipped — {} was not found in the target directory. \
         Build it first: cargo build -p lumit-ofx-testplug",
        test_plugin_file_name()
    );
}

#[test]
fn a_bundle_tree_is_scanned_for_its_binaries() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(binary) = a_bundle_in(root.path()) else {
        skipped("a_bundle_tree_is_scanned_for_its_binaries");
        return;
    };

    assert_eq!(scan_dir(root.path()), vec![binary]);

    let ignored = root.path().join("not-a-bundle");
    assert!(std::fs::create_dir_all(ignored.join("Contents").join(BUNDLE_ARCH_DIR)).is_ok());
    assert_eq!(scan_dir(root.path()).len(), 1);
    assert!(scan_dir(&root.path().join("nowhere")).is_empty());

    // **And a bundle in a folder of its own is found too.** Every suite that
    // ships more than one plugin installs that way — `OFX/Plugins/Red Giant
    // Universe/`, `OFX/Plugins/Magic Bullet Suite/` — and a scan that read only
    // the top of the search path offered a machine full of plugins nothing at
    // all.
    let vendor = root.path().join("A Vendor Suite").join("deeper");
    assert!(std::fs::create_dir_all(&vendor).is_ok());
    let Some(nested) = a_bundle_in(&vendor) else {
        return;
    };
    let found = scan_dir(root.path());
    assert_eq!(found.len(), 2, "the nested bundle was missed: {found:?}");
    assert!(found.contains(&nested));
}

#[test]
fn the_host_is_given_to_a_plugin_once_before_it_is_loaded() {
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let Some(binary) = a_bundle_in(root.path()) else {
        skipped("the_host_is_given_to_a_plugin_once_before_it_is_loaded");
        return;
    };

    // The test's own handle on the same binary. The loader hands back the same
    // module for the same path, so this reads the counters the bundle's copy
    // is writing — and keeps the library alive after the bundle drops it.
    // SAFETY: loading a library runs its initialisers; this one is ours.
    let Ok(probe) = (unsafe { libloading::Library::new(&binary) }) else {
        skipped("the_host_is_given_to_a_plugin_once_before_it_is_loaded");
        return;
    };
    // SAFETY: the three probe exports are declared in the test plugin with
    // exactly this signature.
    let read = |name: &[u8]| -> c_int {
        let symbol: Result<libloading::Symbol<unsafe extern "C" fn() -> c_int>, _> =
            unsafe { probe.get(name) };
        match symbol {
            Ok(symbol) => unsafe { symbol() },
            Err(_) => -1,
        }
    };

    assert_eq!(read(b"LumitTestPlugSetHostCalls\0"), 0);

    let mut bundle = Bundle::open(&binary)
        .map_err(|error| error.to_string())
        .expect("the test plugin is an OFX plugin");
    assert_eq!(
        bundle.plugins().len(),
        lumit_ofx_testplug::PLUGIN_COUNT as usize
    );
    let plugin = &bundle.plugins()[0];
    assert_eq!(plugin.identifier, "com.lumitlab.testplug");
    assert_eq!(plugin.version, (1, 0));
    assert!(plugin.is_supported_image_effect());
    assert_eq!(read(b"LumitTestPlugSetHostCalls\0"), 0);

    // Loading sets the process-wide host name, so it takes the name lock.
    let _name = host_name_lock();
    bundle.load();
    assert_eq!(bundle.plugins()[0].load_status, Some(Status::Ok));
    assert_eq!(
        read(b"LumitTestPlugSetHostCalls\0"),
        lumit_ofx_testplug::PLUGIN_COUNT
    );
    assert_eq!(read(b"LumitTestPlugHostSeenBeforeLoad\0"), 1);

    bundle.load();
    assert_eq!(
        read(b"LumitTestPlugSetHostCalls\0"),
        lumit_ofx_testplug::PLUGIN_COUNT
    );

    let mask = read(b"LumitTestPlugSuiteMask\0");
    let expected = lumit_ofx_testplug::SUITE_PROPERTY
        | lumit_ofx_testplug::SUITE_MEMORY
        | lumit_ofx_testplug::SUITE_MESSAGE
        | lumit_ofx_testplug::SUITE_IMAGE_EFFECT
        | lumit_ofx_testplug::SUITE_PARAMETER
        | lumit_ofx_testplug::SUITE_INTERACT;
    assert_eq!(u32::try_from(mask), Ok(expected));

    let message = lumit_ofx_testplug::LOAD_MESSAGE
        .to_string_lossy()
        .to_string();
    assert!(state().messages.iter().any(|logged| logged.text == message));

    bundle.unload();
    bundle.unload();
    drop(probe);
}

#[cfg(target_os = "windows")]
#[test]
fn a_plugin_finds_the_dlls_shipped_beside_it() {
    let test = "a_plugin_finds_the_dlls_shipped_beside_it";
    let Ok(root) = tempfile::tempdir() else {
        return;
    };
    let needy = std::env::current_exe().ok().and_then(|exe| {
        let examples = exe.parent()?.parent()?.join("examples");
        Some(examples.join("needs_side_dll.dll")).filter(|path| path.is_file())
    });
    let (Some(needy), Some(side)) = (needy, test_plugin()) else {
        eprintln!("{test}: skipped, build it first: cargo test -p lumit-ofx --no-run");
        return;
    };
    let dir = root
        .path()
        .join("Needy.ofx.bundle")
        .join("Contents")
        .join(BUNDLE_ARCH_DIR);
    assert!(std::fs::create_dir_all(&dir).is_ok());
    let binary = dir.join("Needy.ofx");
    assert!(std::fs::copy(&needy, &binary).is_ok());
    assert!(std::fs::copy(&side, dir.join("lumit_side_dep.dll")).is_ok());

    let opened = Bundle::open(&binary);
    assert!(
        opened.is_ok(),
        "the DLL beside the plugin was not found: {:?}",
        opened.err()
    );
}

/// A loaded bundle of the five test plugins, or `None` if the plugin was not
/// built. The temporary directory is handed back with it: dropping it would
/// take the binary out from under the loaded library.
fn a_loaded_bundle(test: &str) -> Option<(tempfile::TempDir, Bundle)> {
    let root = tempfile::tempdir().ok()?;
    let Some(binary) = a_bundle_in(root.path()) else {
        skipped(test);
        return None;
    };
    let mut bundle = Bundle::open(&binary).ok()?;
    // Loading sets the process-wide host name from the quirks table, so it
    // takes the same lock the tests that read that name hold.
    {
        let _name = host_name_lock();
        bundle.load();
    }
    Some((root, bundle))
}

fn found<'a>(report: &'a ScanReport, identifier: &str, major: u32) -> Option<&'a DescribedPlugin> {
    report.effects.iter().find(|effect| {
        effect.descriptor.identifier == identifier && effect.descriptor.version.0 == major
    })
}

/// A schema as one stable block of text: the assertion is the whole shape at
/// once, so a change to any of it is a change somebody has to type.
fn render(schema: &EffectSchema) -> String {
    let mut out = format!(
        "match_name = {}\nlabel = {}\nversion = {}\ncategory = {:?}\ncost = {:?}\n\
         roi = {:?}\ntemporal = {:?}\npremultiplied = {}\nmatte = {:?}\n",
        schema.match_name,
        schema.label,
        schema.version,
        schema.category,
        schema.traits.cost,
        schema.traits.roi,
        schema.traits.temporal,
        schema.traits.premultiplied,
        schema.matte,
    );
    for param in schema.params {
        out.push_str(&format!(
            "param {} | {} | {:?} | {:?}\n",
            param.id, param.label, param.kind, param.unit
        ));
    }
    for group in schema.groups {
        out.push_str(&format!(
            "group {} | {:?} | collapsed {}\n",
            group.label, group.params, group.collapsed
        ));
    }
    out
}

#[test]
fn a_plugin_describes_itself_into_the_schema_a_built_in_has() {
    let Some((_root, bundle)) = a_loaded_bundle("a_plugin_describes_itself_into_the_schema") else {
        return;
    };
    let report = describe_bundle(&bundle);
    let full = found(&report, "com.lumitlab.testplug", 1).expect("the full plugin described");

    assert_eq!(full.descriptor.label, "Test plug");
    assert_eq!(full.descriptor.grouping, "Lumit/Test");
    assert_eq!(
        full.descriptor.contexts,
        vec![Context::Filter, Context::General],
        "a plugin offering both is driven as the simpler one"
    );
    assert!(full.descriptor.temporal, "it declared temporal clip access");
    assert_eq!(
        full.descriptor
            .clips
            .iter()
            .map(|clip| clip.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Source", "Output"]
    );
    assert_eq!(
        full.descriptor.unrepresented(),
        vec![
            ("caption", "OfxParamTypeString"),
            ("vendorBlob", "OfxParamTypeCustom"),
        ]
    );

    let expected = "\
match_name = ofx:com.lumitlab.testplug
label = Test plug
version = 1
category = Utility
cost = Heavy
roi = FullFrame
temporal = [-1, 0, 1]
premultiplied = true
matte = None
param lutPath | LUT file | File { filter: [], filter_name: \"All files\" } | Raw
param trigger | Trigger | Action | Raw
param gain | Gain | Float { default: 0.5, slider: (0.0, 2.0), hard: (Some(0.0), Some(4.0)) } | Raw
param rotation | Rotation | Angle { default: 45.0, dial_step: 1.0 } | Degrees
param centre_x | Centre X | Float { default: 0.0, slider: (-100.0, 100.0), hard: (None, None) } | Px
param centre_y | Centre Y | Float { default: 0.0, slider: (-100.0, 100.0), hard: (None, None) } | Px
param offset_x | Offset X | Float { default: 1.0, slider: (0.0, 1.0), hard: (None, None) } | Raw
param offset_y | Offset Y | Float { default: 2.0, slider: (0.0, 1.0), hard: (None, None) } | Raw
param offset_z | Offset Z | Float { default: 3.0, slider: (0.0, 1.0), hard: (None, None) } | Raw
param count | Count | Int { default: 3, slider: (1, 10), hard: (Some(1), Some(10)) } | Raw
param size_x | Size X | Int { default: 640, slider: (0, 100), hard: (None, None) } | Raw
param size_y | Size Y | Int { default: 480, slider: (0, 100), hard: (None, None) } | Raw
param enabled | Enabled | Bool { default: true } | Raw
param mode | Mode | Choice { options: [\"Soft\", \"Hard\", \"Wild\"], default: 1, dividers_after: [] } | Raw
param tint | Tint | Colour { default: [0.25, 0.5, 0.75, 1.0], range: (0.0, 1.0) } | Raw
param wash | Wash | Colour { default: [1.0, 0.0, 0.0, 1.0], range: (0.0, 1.0) } | Raw
group Files | [\"lutPath\", \"trigger\"] | collapsed false
group Advanced | [\"offset_x\", \"offset_y\", \"offset_z\", \"count\"] | collapsed true
";
    assert_eq!(render(&full.schema), expected);

    // A point is two adjacent number rows, which is what makes the panel fold
    // it into one, and the convention applies to a plugin's rows
    // unchanged. The 3-D Offset folds its x and y and leaves z beside them,
    // which is what the rule says and what a built-in with those three ids
    // would get.
    assert_eq!(
        full.schema
            .pairs()
            .map(|pair| pair.stem)
            .collect::<Vec<_>>(),
        vec!["centre", "offset"]
    );
}

/// A picture whose every pixel says where it is and which channel it is, so an
/// upside-down or mirrored frame is obvious rather than plausible.
fn a_test_frame(width: usize, height: usize) -> Frame16 {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(f16::from_f32(x as f32 / 16.0));
            pixels.push(f16::from_f32(y as f32 / 16.0));
            // A value above one, because the working space is scene-linear and
            // highlights above one are legal and meaningful (docs/08 §2.1).
            pixels.push(f16::from_f32(2.5));
            pixels.push(f16::ONE);
        }
    }
    Frame16::from_pixels(width, height, pixels).expect("the count matches the size")
}

fn a_described_bundle(test: &str) -> Option<(tempfile::TempDir, Bundle, ScanReport)> {
    let (root, bundle) = a_loaded_bundle(test)?;
    let report = describe_bundle(&bundle);
    Some((root, bundle, report))
}

fn plugin_of<'a>(bundle: &'a Bundle, identifier: &str) -> &'a crate::bundle::PluginRef {
    bundle
        .plugins()
        .iter()
        .find(|plugin| plugin.identifier == identifier)
        .expect("the test bundle declares it")
}

fn described<'a>(report: &'a ScanReport, identifier: &str) -> &'a DescribedPlugin {
    report
        .effects
        .iter()
        .find(|effect| effect.descriptor.identifier == identifier)
        .expect("the plugin described itself")
}

fn action_log(probe: &libloading::Library) -> Vec<String> {
    // SAFETY: the export is declared in the test plugin with this signature.
    let symbol: Result<libloading::Symbol<unsafe extern "C" fn(*mut c_char, c_int) -> c_int>, _> =
        unsafe { probe.get(b"LumitTestPlugActionLog\0") };
    let Ok(symbol) = symbol else {
        return Vec::new();
    };
    let mut buffer = vec![0 as c_char; 4096];
    // SAFETY: the buffer is 4096 writable bytes, which is what is promised.
    let _ = unsafe { symbol(buffer.as_mut_ptr(), 4096) };
    // SAFETY: the plugin wrote a NUL-terminated string into the buffer.
    let text = unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    if text.is_empty() {
        return Vec::new();
    }
    text.split(',').map(str::to_owned).collect()
}

fn probe_call(probe: &libloading::Library, name: &[u8]) -> c_int {
    // SAFETY: every probe named this way is declared with this signature.
    let symbol: Result<libloading::Symbol<unsafe extern "C" fn() -> c_int>, _> =
        unsafe { probe.get(name) };
    match symbol {
        // SAFETY: as above.
        Ok(symbol) => unsafe { symbol() },
        Err(_) => -1,
    }
}

fn probe_set(probe: &libloading::Library, name: &[u8], value: c_int) {
    // SAFETY: every setter named this way is declared with this signature.
    let symbol: Result<libloading::Symbol<unsafe extern "C" fn(c_int)>, _> =
        unsafe { probe.get(name) };
    if let Ok(symbol) = symbol {
        // SAFETY: as above.
        unsafe { symbol(value) };
    }
}

/// A handle on the loaded plugin binary of our own, so the probes can be read.
/// The loader hands back the same module for the same path, so this reads the
/// counters the bundle's copy is writing.
fn a_probe(bundle: &Bundle) -> Option<libloading::Library> {
    // SAFETY: loading a library runs its initialisers; this one is ours, and it
    // is already loaded, so this only takes a second reference to it.
    unsafe { libloading::Library::new(bundle.path()) }.ok()
}

/// The image ledger is process-wide, and so is the assertion two tests below
/// make about it: *every picture the host handed a plugin was let go of*. That
/// question has no answer while another test's render is in flight — the count
/// it reads would be somebody else's — so every test that hands images to a
/// plugin takes this first. It is the only lock in the suite, it is held for
/// the length of one test, and a test that fails while holding it poisons
/// nothing worth keeping.
/// The host's name is one process-wide property: a test that changes
/// it, and the golden that reads it, take this so neither sees the other's.
fn host_name_lock() -> std::sync::MutexGuard<'static, ()> {
    static NAME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    NAME.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn image_ledger() -> std::sync::MutexGuard<'static, ()> {
    static LEDGER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LEDGER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn render_once(
    bundle: &Bundle,
    report: &ScanReport,
    identifier: &str,
    request: &RenderRequest,
    values: &ParamSnapshot,
) -> Result<Rendered, RenderError> {
    let plugin = plugin_of(bundle, identifier);
    let descriptor = &described(report, identifier).descriptor;
    let instance =
        Instance::create(plugin, descriptor, Context::Filter, values).map_err(RenderError::Host)?;
    let token = Epoch::new().token();
    let rendered = crate::render::render(plugin, &instance, request, &token);
    instance.destroy(plugin).expect("it was destroyed");
    rendered
}

use crate::def::{LocalHost, OfxEffectDef, PluginHost, Rendering};
use crate::describe::PluginDescriptor;
use lumit_core::fx::{params::Params, params::Value, registry::EffectDef};
use lumit_core::model::EffectValue;

struct DeadHost;

impl PluginHost for DeadHost {
    fn render(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        _params: &ParamSnapshot,
        source: Frame16,
        _neighbours: &[(i32, Frame16)],
    ) -> Rendering {
        Rendering {
            frame: source,
            error: Some("the plugin is disabled for this session".to_owned()),
        }
    }

    fn frames_needed(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        _params: &ParamSnapshot,
    ) -> Option<Vec<i32>> {
        None
    }

    fn press(
        &self,
        _instance: uuid::Uuid,
        _time: f64,
        _params: &ParamSnapshot,
        _name: &str,
        _source: Frame16,
    ) -> Result<crate::instance::Settled, String> {
        Err("the plugin is disabled".to_owned())
    }
}

fn a_leaked_schema(report: &ScanReport, identifier: &str, major: u32) -> &'static EffectSchema {
    let found = found(report, identifier, major).expect("the plugin described itself");
    Box::leak(Box::new(found.schema))
}

/// A described plugin, hosted in process, as an entry in the effect catalogue.
///
/// The bundle is handed to the host, and the definition is leaked into the
/// catalogue, so both live as long as the process — which is what registration
/// means.
fn a_registered_plugin(test: &str, identifier: &str, major: u32) -> Option<&'static EffectSchema> {
    let (root, bundle, report) = a_described_bundle(test)?;
    let schema = a_leaked_schema(&report, identifier, major);
    let descriptor = found(&report, identifier, major)?.descriptor.clone();
    let host = std::sync::Arc::new(LocalHost::new(bundle, descriptor.clone()));
    let def = OfxEffectDef::new(&descriptor, schema, host).leak();
    let registered = lumit_core::fx::catalogue::BUILTIN_DEFS.register(def);
    // The temporary directory outlives nothing on purpose: the library is open
    // and stays open, and Windows will not delete an open binary. Leaking the
    // handle is how the test says so rather than failing on the tidy-up.
    std::mem::forget(root);
    registered.then_some(schema)
}

mod effects;
mod rendering;
