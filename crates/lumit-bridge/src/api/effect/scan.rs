use super::{BridgePluginScan, BridgeScanProgress, BridgeScanStage};
use crate::frb_generated::StreamSink;

pub(super) fn run(progress: Option<StreamSink<BridgeScanProgress>>) -> BridgePluginScan {
    let say = |stage, bundle: &str, effect: &str, done: usize, total: usize| {
        if let Some(sink) = &progress {
            let _ = sink.add(BridgeScanProgress {
                stage,
                bundle: bundle.to_owned(),
                effect: effect.to_owned(),
                done: u32::try_from(done).unwrap_or(u32::MAX),
                total: u32::try_from(total).unwrap_or(u32::MAX),
            });
        }
    };

    say(BridgeScanStage::Extensions, "", "", 0, 1);
    let (lfx_added, lfx_skipped) = crate::api::extensions::register_effects();
    let prefs = lumit_project::plugins::PluginPrefs::load_default();

    lumit_ofx::discover::set_disabled(&prefs.disabled);
    let options = lumit_ofx::discover::ScanOptions {
        disabled: prefs.disabled.clone(),
        ..crate::api::extensions::scan_options(&prefs)
    };
    let effects = || {
        let opening = std::cell::RefCell::new((String::new(), 0, 0));
        lumit_ofx::discover::scan_reporting(
            &options,
            &mut |def| {
                let added = lumit_render::gpufx::ofx::register(def);
                if added {
                    let (bundle, done, total) = &*opening.borrow();
                    say(
                        BridgeScanStage::Effects,
                        bundle,
                        def.schema().label,
                        *done,
                        *total,
                    );
                }
                added
            },
            &mut |binary, done, total| {
                *opening.borrow_mut() = (bundle_name(binary), done, total);
                say(
                    BridgeScanStage::Effects,
                    &bundle_name(binary),
                    "",
                    done,
                    total,
                );
            },
        )
    };
    #[cfg(not(target_arch = "wasm32"))]
    let show_audio = std::sync::atomic::AtomicBool::new(false);
    #[cfg(not(target_arch = "wasm32"))]
    let (outcome, audio) = std::thread::scope(|scope| {
        use std::sync::atomic::Ordering;
        let audio_scan = || {
            crate::api::audio_plugins::prepare(None, &|| false, &mut |binary, done, total| {
                if show_audio.load(Ordering::Acquire) {
                    say(
                        BridgeScanStage::Audio,
                        &bundle_name(binary),
                        "",
                        done,
                        total,
                    );
                }
            })
        };
        let worker = std::thread::Builder::new()
            .name("lumit-audio-discovery".into())
            .spawn_scoped(scope, audio_scan);
        let outcome = effects();
        show_audio.store(true, Ordering::Release);
        let prepared = match worker {
            Ok(worker) => worker.join().ok().and_then(Result::ok),
            Err(_) => audio_scan().ok(),
        };
        (outcome, prepared.and_then(|scan| scan.publish().ok()))
    });
    #[cfg(target_arch = "wasm32")]
    let (outcome, audio) = (effects(), None::<BridgePluginScan>);
    let mut scan = BridgePluginScan {
        registered: lfx_added
            .into_iter()
            .chain(outcome.registered.iter().map(|found| found.label.clone()))
            .collect(),
        skipped: lfx_skipped.into_iter().chain(outcome.skipped).collect(),
    };
    if let Some(audio) = audio {
        scan.registered.extend(audio.registered);
        scan.skipped.extend(audio.skipped);
    }

    if !scan.skipped.is_empty() {
        if let Some(dir) = lumit_project::plugins::plugin_prefs_path()
            .as_deref()
            .and_then(std::path::Path::parent)
        {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join("plugin-scan.txt"), scan.skipped.join("\n"));
        }
    }
    scan
}

fn bundle_name(binary: &std::path::Path) -> String {
    binary
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
