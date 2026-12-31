use super::{BridgePluginScan, BridgeScanProgress, BridgeScanStage};
use crate::frb_generated::StreamSink;

pub(super) fn run(
    progress: Option<StreamSink<BridgeScanProgress>>,
    again: bool,
) -> BridgePluginScan {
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
        again,
        ..crate::api::extensions::scan_options(&prefs)
    };
    let effects = || {
        let opening = std::cell::RefCell::new((String::new(), 0, 0));
        lumit_ofx::discover::start(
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
            crate::api::audio_plugins::prepare(None, true, &|| false, &mut |binary, done, total| {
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
    let (outcome, picture) = outcome;
    let mut scan = BridgePluginScan {
        late: outcome.late as u32,
        newly_silent: false,
        registered: lfx_added
            .into_iter()
            .chain(outcome.registered.iter().map(|found| found.label.clone()))
            .collect(),
        skipped: lfx_skipped.into_iter().chain(outcome.skipped).collect(),
    };
    let pending = audio.as_ref().is_some_and(|a| a.late > 0);
    if let Some(audio) = audio {
        scan.late = scan.late.saturating_add(audio.late);
        scan.registered.extend(audio.registered);
        scan.skipped.extend(audio.skipped);
    }

    if let Ok(mut slot) = LATE.lock() {
        *slot = Some((picture, pending, scan.skipped.clone()));
    }
    keep_report(&scan.skipped, scan.late);
    scan
}

type Late = (lumit_ofx::discover::late::Late, bool, Vec<String>);
static LATE: std::sync::Mutex<Option<Late>> = std::sync::Mutex::new(None);

pub(super) fn finish() -> BridgePluginScan {
    let Some((picture, pending, mut skipped)) = LATE.lock().ok().and_then(|mut slot| slot.take())
    else {
        return BridgePluginScan::default();
    };
    let rest = picture.finish(
        &mut |def| lumit_render::gpufx::ofx::register(def),
        &mut |_, _, _| {},
    );
    let mut scan = BridgePluginScan {
        late: rest.late as u32,
        newly_silent: rest.newly_silent,
        registered: rest.registered.into_iter().map(|p| p.label).collect(),
        skipped: rest.skipped,
    };
    if pending {
        if let Ok(audio) =
            crate::api::audio_plugins::prepare(None, false, &|| false, &mut |_, _, _| {})
                .and_then(|prepared| prepared.publish())
        {
            scan.late = scan.late.saturating_add(audio.late);
            scan.newly_silent |= audio.newly_silent;
            scan.registered.extend(audio.registered);
            scan.skipped.extend(audio.skipped);
        }
    }
    skipped.extend_from_slice(&scan.skipped);
    keep_report(&skipped, scan.late);
    scan
}

fn keep_report(skipped: &[String], late: u32) {
    super::SILENT.store(late > 0, std::sync::atomic::Ordering::Relaxed);
    if !skipped.is_empty() {
        if let Some(dir) = lumit_project::plugins::plugin_prefs_path()
            .as_deref()
            .and_then(std::path::Path::parent)
        {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join("plugin-scan.txt"), skipped.join("\n"));
        }
    }
}

fn bundle_name(binary: &std::path::Path) -> String {
    binary
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
