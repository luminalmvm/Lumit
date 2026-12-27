use clap_sys::ext::params::CLAP_PARAM_IS_AUTOMATABLE;

use super::*;
use crate::describe::ParamDescription;
use crate::schema::schema_of;

fn a_module(id: &str, (min, max, default): (f64, f64, f64)) -> CachedModule {
    let descriptor = PluginDescriptor {
        abi: crate::abi::Abi::Clap,
        id: id.to_owned(),
        label: "Gain".to_owned(),
        vendor: "Vendor".to_owned(),
        version: "1.0".to_owned(),
        features: Vec::new(),
        ports: crate::describe::Ports::default(),
        params: vec![ParamDescription {
            id: 1,
            name: "Gain".to_owned(),
            module: String::new(),
            min,
            max,
            default,
            flags: CLAP_PARAM_IS_AUTOMATABLE,
        }],
        reports_latency: false,
    };
    CachedModule {
        revision: DESCRIPTOR_REVISION,
        stamp: (4096, 1_766_000_000_000_000_001),
        report: ScanReport {
            described: vec![descriptor],
            ..ScanReport::default()
        },
        disabled: BTreeSet::new(),
        silent: false,
    }
}

#[test]
fn a_plugin_without_a_finite_range_is_kept_in_the_cache_beside_the_others() {
    let cache: ScanCache = [
        ("closed", (-60.0, 12.0, 0.0)),
        ("no lowest", (f64::NEG_INFINITY, 12.0, -6.0)),
        ("no highest", (0.0, f64::INFINITY, 1.5)),
        ("no numbers", (f64::NAN, f64::NAN, f64::NAN)),
    ]
    .into_iter()
    .map(|(id, range)| (PathBuf::from(id), a_module(id, range)))
    .collect();

    let kept = serde_json::to_string(&cache).unwrap();
    let read: ScanCache = serde_json::from_str(&kept).unwrap();

    let row =
        |module: &CachedModule| schema_of(&module.report.described[0]).unwrap().params[0].kind;
    assert_eq!(read.len(), cache.len());
    for (path, module) in &cache {
        assert_eq!(row(&read[path]), row(module), "{}", path.display());
    }
    assert_eq!(read[Path::new("closed")], cache[Path::new("closed")]);
}
