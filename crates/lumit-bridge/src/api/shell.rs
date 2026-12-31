//! The shell's readouts and its crash-recovery surface.
//!
//! # In plain terms
//!
//! Three things the window around the panels needs and no panel does: what this
//! build of the engine actually is (the splash's boot lines), how hard the
//! engine is finding playback (the quality tier), and the safety net — the
//! rotating autosaves and the crash journal that together mean a session ending
//! badly does not end your work.
//!
//! None of it is undoable, because none of it changes the document. Asking is
//! always safe; the two that *do* write (autosave, restore) say so in their
//! names.

use std::path::Path;

use flutter_rust_bridge::frb;
use lumit_project::JournalFile;
use uuid::Uuid;

use crate::api::{project::ProjectReference, BridgeError};
use crate::frb_generated::StreamSink;

/// What this build can truthfully say about itself at load time.
///
/// Facts only. The GPU adapter is not named, because it is not known until the
/// first render — a splash that claimed one would be inventing it.
#[frb(sync)]
pub fn boot_log() -> Vec<String> {
    vec![
        format!("lumit-bridge {}", env!("CARGO_PKG_VERSION")),
        format!(
            "media (decode/probe): {}",
            if cfg!(target_arch = "wasm32") {
                // The page's own decoders, through MediaBunny.
                "WebCodecs"
            } else if cfg!(feature = "media") {
                "on — FFmpeg linked"
            } else {
                "off"
            }
        ),
        // Not conditional: rendering is not a feature. Said anyway, because the
        // splash is where somebody looks when nothing is drawing.
        "compositor: linked — GPU adapter probed on first render".to_owned(),
        format!(
            "zero-copy Viewer: {}",
            if cfg!(all(
                any(windows, target_os = "linux"),
                feature = "desktop-vulkan"
            )) || cfg!(all(target_os = "linux", feature = "shared-texture-linux"))
                || cfg!(all(target_os = "macos", feature = "shared-texture-macos"))
            {
                "shared texture"
            } else if cfg!(target_arch = "wasm32") {
                "canvas"
            } else {
                "read-back path"
            }
        ),
    ]
}

/// How coarsely playback is currently rendering.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgePlaybackTier {
    /// 1 = full, 2 = half, 3 = third, 4 = quarter.
    pub tier: u32,
    /// The render scale that tier means, `1.0 / tier`.
    pub scale: f32,
}

/// The tier in force. A readout, not a setting: the controller measures real
/// render costs and decides, so there is nothing here to set.
#[frb(sync)]
pub fn playback_tier() -> BridgePlaybackTier {
    let tier = crate::realtime::tier();
    BridgePlaybackTier {
        tier,
        scale: crate::realtime::tier_scale(tier),
    }
}

/// Start the controller again, optimistic at full.
///
/// Called when playback stops or the composition changes, so a fresh run does
/// not inherit a tier that a different, heavier comp earned.
#[frb(sync)]
pub fn reset_realtime() -> BridgePlaybackTier {
    crate::realtime::reset();
    playback_tier()
}

/// Render live drags at the Viewer's own resolution instead of the drag budget.
///
/// The drag budget draws a slow preview coarser so the picture keeps up
/// with the pointer, and normally no flag from the frontend touches it. This
/// is that flag, and only that: `true` renders a dragged frame exactly as a
/// committed one, sharp and as slow as the composition really is. Everything
/// else about a drag is unchanged.
///
/// A setting rather than a render argument, so it cannot be forgotten by a new
/// drag call site — the same reason the reduction itself lives in the worker.
/// The engine holds the live choice with no store behind it, so the settings
/// file carries it and hands it back at boot, as the cache budgets do.
#[frb(sync)]
pub fn set_full_res_drag_previews(full_res: bool) {
    crate::realtime::set_full_res_drags(full_res);
}

/// The **Adaptive resolution limit** for scrubbing, edits and adaptive playback.
/// Zero is Auto, one disables reductions and 2, 4, 8 or 16 cap the divisor.
#[frb(sync)]
pub fn set_drag_resolution_limit(divisor: u32) {
    crate::realtime::set_drag_limit(divisor);
}

/// **Wireframe while dragging** (Settings → Performance): a drag draws each
/// layer as the outline of its rectangle, and the release draws the frame.
#[frb(sync)]
pub fn set_wireframe_drags(on: bool) {
    crate::realtime::set_wireframe_drags(on);
}

/// **Live Update** (the Viewer's menu): off, a drag draws no frame until the
/// release.
#[frb(sync)]
pub fn set_live_update(on: bool) {
    crate::realtime::set_live_update(on);
}

/// **Decode footage at shown size** (Settings → Performance and the Viewer's
/// bar): a footage layer shown smaller than its own size is decoded no larger
/// for the preview. Export always decodes at full size.
#[frb(sync)]
pub fn set_decode_at_shown_size(on: bool) {
    crate::realtime::set_decode_at_shown_size(on);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BridgeVideoDecoder {
    Automatic,
    Vulkan,
    Nvdec,
    Direct3d11,
    Vaapi,
    VideoToolbox,
    Software,
}

impl BridgeVideoDecoder {
    const ALL: [Self; 7] = [
        Self::Automatic,
        Self::Vulkan,
        Self::Nvdec,
        Self::Direct3d11,
        Self::Vaapi,
        Self::VideoToolbox,
        Self::Software,
    ];

    fn decoder(self) -> lumit_media::decode::backend::Decoder {
        use lumit_media::decode::backend::Decoder;
        match self {
            Self::Automatic => Decoder::Automatic,
            Self::Vulkan => Decoder::Vulkan,
            Self::Nvdec => Decoder::Nvdec,
            Self::Direct3d11 => Decoder::Direct3d11,
            Self::Vaapi => Decoder::Vaapi,
            Self::VideoToolbox => Decoder::VideoToolbox,
            Self::Software => Decoder::Software,
        }
    }
}

#[frb(sync)]
pub fn video_decoder_options() -> Vec<BridgeVideoDecoder> {
    let vendor = lumit_gpu::adapter_ids().map(|(vendor, _)| vendor);
    BridgeVideoDecoder::ALL
        .into_iter()
        .filter(|d| d.decoder().available(vendor))
        .collect()
}

#[frb(sync)]
pub fn active_video_decoders() -> Vec<BridgeVideoDecoder> {
    BridgeVideoDecoder::ALL
        .into_iter()
        .filter(|d| d.decoder().active())
        .collect()
}

#[frb(sync)]
pub fn set_video_decoder(mode: BridgeVideoDecoder) {
    lumit_media::decode::backend::select(mode.decoder());
}

/// The widest and tallest picture the renderer makes, in pixels. Held to what
/// the graphics card takes.
#[frb(sync)]
pub fn largest_picture() -> u32 {
    lumit_core::largest_picture::side()
}

/// The sides [`largest_picture`] may be set to on this machine, smallest
/// first: as far as the card takes, while one picture at 16-bit (8 bytes a
/// pixel) is no more than a quarter of the graphics memory, or of the
/// machine's where the card does not say.
// ponytail: a quarter of memory for one picture is a rule of thumb. A graph
// holds a few at once, so measure a heavy one if a size still runs out.
#[frb(sync)]
pub fn largest_picture_choices() -> Vec<u32> {
    let card = lumit_core::largest_picture::card();
    LARGEST_PICTURES
        .into_iter()
        .filter(|&side| side == LARGEST_PICTURES[0] || (side <= card && memory_takes(side)))
        .collect()
}

/// Set [`largest_picture`], to the largest choice no bigger than `side` that
/// the memory takes. The card is held to when the picture is made, since a
/// setting handed back at boot comes before the card is open. Held the way
/// the drag setting above is.
#[frb(sync)]
pub fn set_largest_picture(side: u32) {
    let fits = LARGEST_PICTURES
        .into_iter()
        .rfind(|&s| s <= side && memory_takes(s))
        .unwrap_or(LARGEST_PICTURES[0]);
    lumit_core::largest_picture::set(fits);
}

const LARGEST_PICTURES: [u32; 3] = [lumit_core::largest_picture::DEFAULT_SIDE, 16_384, 32_768];

fn memory_takes(side: u32) -> bool {
    let memory = match crate::api::system::video_memory_bytes() {
        0 => crate::api::system::system_memory_bytes(),
        bytes => bytes,
    };
    u64::from(side).pow(2) * 8 <= memory / 4
}

/// Whether OFX plugins render on the graphics card where they can. Kept with
/// the plugin preferences.
#[frb(sync)]
pub fn plugins_on_graphics_card() -> bool {
    !lumit_project::plugins::PluginPrefs::load_default().plugins_on_cpu
}

/// Turn plugin rendering on the graphics card on or off. Each plugin broker it
/// changes starts again in the background, after the frame it is drawing.
///
/// # Errors
///
/// [`BridgeError::WriteFailed`] when the preference could not be written.
#[frb(sync)]
pub fn set_plugins_on_graphics_card(on: bool) -> Result<(), BridgeError> {
    lumit_ofx::gpu::set_enabled(on);
    let _ = std::thread::Builder::new()
        .name("plugins on the card".to_owned())
        .spawn(lumit_ofx::discover::follow_gpu_setting);
    let mut prefs = lumit_project::plugins::PluginPrefs::load_default();
    if prefs.plugins_on_cpu != on {
        return Ok(());
    }
    prefs.plugins_on_cpu = !on;
    prefs.save_default().map_err(|_| BridgeError::WriteFailed)
}

/// What Discord shows under the person's name while Lumit is open.
///
/// `show` off takes Lumit out of their status. On, it says Lumit is open, and
/// names the project and the composition when it is given them. The setting is
/// held the way the drag setting above is, and the frontend calls this again
/// whenever either name changes.
#[frb(sync)]
pub fn set_discord_status(show: bool, project: Option<String>, comp: Option<String>) {
    crate::presence::set(show.then_some(crate::presence::Status { project, comp }));
}

/// One rotating autosave beside a project.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAutosave {
    /// 1 is the newest.
    pub slot: u32,
    pub path: String,
}

/// How often Lumit writes a rotating copy of every open project, and how many
/// copies it keeps (docs/10-FILE-FORMAT.md §4).
///
/// `minutes` of 0 turns autosave off, which is a setting a user is entitled to
/// hold. Both values are application settings rather than project data — how
/// often this machine copies your work is a property of the machine — so the
/// frontend owns the file they live in and calls this at boot and on every
/// change. The timer itself is the engine's, because the document is.
///
/// Nothing is written for a project that has not moved since its last save or
/// its own last autosave. One that has never been saved is copied beside its
/// crash journal.
#[frb(sync)]
pub fn set_autosave(minutes: u32, keep: u32) {
    crate::autosave::schedule(minutes, keep);
}

/// The autosaves beside `project`, newest first.
///
/// An empty list is an ordinary answer, not an error: a project that has never
/// been open long enough to autosave simply has none. Stateless, so a free
/// function — the recovery dialogue runs before anything is loaded.
#[frb(sync)]
pub fn list_autosaves(project: String) -> Vec<BridgeAutosave> {
    lumit_project::beside::autosaves(Path::new(&project))
        .into_iter()
        .map(|(slot, path)| BridgeAutosave {
            slot,
            path: path.to_string_lossy().into_owned(),
        })
        .collect()
}

/// What a journal replay recovered.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeRecovery {
    /// Ops found in the journal.
    pub found: u32,
    /// Ops that still applied. Fewer than `found` means the journal ran past
    /// what the saved document can take — the replay stops at the first op that
    /// no longer applies rather than skipping it, because every op after one
    /// that failed was written against a document that no longer exists.
    pub replayed: u32,
    /// True when the replay was stopped. The project and its journal are then
    /// as they were, so the edits can still be restored.
    pub cancelled: bool,
}

impl ProjectReference {
    /// Write a rotating autosave beside `project_path`, keeping `keep` slots.
    ///
    /// Deliberately does **not** move the project's own path: an autosave is a
    /// safety copy, and the next Save must still write the file the user chose.
    /// The document is rebased against the project folder first, so no
    /// machine-specific path is written into a copy that may be opened
    /// elsewhere.
    ///
    /// The read guard covers the decision and an `Arc` clone of the document,
    /// and is dropped before anything touches the disk: serialising and fsyncing
    /// a project is far too slow to hold a lock across, and a lock held here is
    /// the whole interface waiting (docs/14 §5, and the shape `measure_document`
    /// was corrected into).
    #[frb(sync)]
    pub fn autosave(&self, project_path: String, keep: u32) -> Result<String, BridgeError> {
        let state = self.state()?;
        let (document, target) = {
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            let target = if project_path.trim().is_empty() {
                state.path.clone().ok_or(BridgeError::NoProjectPath)?
            } else {
                std::path::PathBuf::from(project_path)
            };
            (state.store.snapshot(), target)
        };

        let dir = target.parent().unwrap_or_else(|| std::path::Path::new(""));
        let doc = lumit_project::rebase_for_save(&document, dir);

        lumit_project::autosave(&doc, &target, keep.max(1) as usize)
            .map(|written| written.to_string_lossy().into_owned())
            .map_err(|_| BridgeError::WriteFailed)
    }

    /// Whether the journal holds edits from a run that never closed this
    /// project, which is a crash or a power cut. Asked once, as the project
    /// opens, to decide whether to offer them back.
    #[frb(sync)]
    #[must_use]
    pub fn ended_badly(&self) -> bool {
        self.journal_file()
            .is_some_and(|journal| journal.ended_badly())
    }

    /// Note that the project is being left on purpose, for the application
    /// quitting. Closing or replacing a project notes it by itself.
    #[frb(sync)]
    pub fn note_clean_exit(&self) {
        // Quitting drops nothing, so sharing is let go of as a close does it.
        crate::api::share::stop(self.id);
        if let Ok(state) = self.state() {
            if let Ok(state) = state.read() {
                crate::api::state::discard_unsaved_journal(&state);
            }
        }
    }

    /// Throw away the edits a crash left in the journal, for somebody who was
    /// offered them and said no.
    #[frb(sync)]
    pub fn discard_journal(&self) {
        if let Some(journal) = self.journal_file() {
            let _ = journal.clear();
        }
    }

    fn journal_file(&self) -> Option<lumit_project::JournalFile> {
        let state = self.state().ok()?;
        let state = state.read().ok()?;
        let journal = state.journal.lock().ok()?;
        journal.clone()
    }

    /// Open `project_path` and replay its crash journal on top of it.
    ///
    /// This is the whole point of the journal: a session that ended badly left
    /// its edits there, and this is what puts them back. The replay stops at the
    /// first op that no longer applies — see [`BridgeRecovery::replayed`].
    ///
    /// Not sync: it reads the whole project again. `on_progress` hears the
    /// fraction of the edits replayed, and
    /// [`crate::api::import::cancel_import`] stops it before anything is
    /// swapped.
    pub fn restore_journal(
        &self,
        project_path: String,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<BridgeRecovery, BridgeError> {
        let path = lumit_project::connections::behind_link(project_path.into())
            .ok_or(BridgeError::ReadFailed)?;
        let journal = |id| crate::api::state::journal_file(id, Some(&path));
        self.restore_from(&path, Some(&path), journal, on_progress.as_ref())
    }

    pub fn restore_never_saved(
        &self,
        autosave: bool,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<BridgeRecovery, BridgeError> {
        let left = crate::never_saved::take().ok_or(BridgeError::ReadFailed)?;
        let restored = self.restore_left(&left, autosave, on_progress.as_ref());
        if !matches!(restored, Ok(done) if !done.cancelled) {
            crate::never_saved::keep(left);
        }
        restored
    }

    #[frb(ignore)]
    fn restore_left(
        &self,
        left: &JournalFile,
        autosave: bool,
        on_progress: Option<&StreamSink<f64>>,
    ) -> Result<BridgeRecovery, BridgeError> {
        let start = left.start_file().ok_or(BridgeError::ReadFailed)?;
        let start = start.to_string_lossy().into_owned();
        if !autosave {
            let journal = |_| Some(left.clone());
            return self.restore_from(Path::new(&start), None, journal, on_progress);
        }
        let copies = list_autosaves(start);
        let copy = copies.first().ok_or(BridgeError::ReadFailed)?;
        let copy = Path::new(&copy.path);
        let restored = self.restore_from(copy, None, |_| None, on_progress)?;
        if !restored.cancelled && left.start_from(copy).is_ok() {
            let project = self.state()?;
            let journal = {
                let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
                std::sync::Arc::clone(&state.journal)
            };
            *journal.lock().map_err(|_| BridgeError::WriteFailed)? = Some(left.clone());
        }
        Ok(restored)
    }

    #[frb(ignore)]
    fn restore_from(
        &self,
        file: &Path,
        saved_at: Option<&Path>,
        journal_of: impl FnOnce(Uuid) -> Option<JournalFile>,
        on_progress: Option<&StreamSink<f64>>,
    ) -> Result<BridgeRecovery, BridgeError> {
        crate::packing::begin();
        let mut report = crate::packing::progress(|fraction| {
            if let Some(sink) = on_progress {
                let _ = sink.add(fraction);
            }
        });
        let mut journal = None;
        let (mut doc, found, replayed) = lumit_project::recover(
            file,
            |id| {
                journal = journal_of(id);
                journal
                    .as_ref()
                    .map_or_else(|| Ok(Vec::new()), |j| j.read())
            },
            |done, of| report(done as u64, of as u64),
        )
        .map_err(|_| BridgeError::ReadFailed)?;
        let (found, replayed) = (found as u32, replayed as u32);
        // The switch for packing every save, as an open leaves it: believed
        // only when this machine switched it on for this file.
        let auto_pack_here =
            doc.auto_pack && saved_at.is_some_and(|path| crate::packing::auto_packs(doc.id, path));
        doc.auto_pack = auto_pack_here;
        // Packed footage whose file has gone is read from the copy the open
        // made. Nothing is copied here unless that copy has been deleted.
        let dir = file.parent().unwrap_or_else(|| Path::new(""));
        crate::packing::restore(&mut doc, file, dir, |_| {});
        if !crate::packing::cancelled() {
            crate::footage::find_all(&mut doc, Some(file), dir);
        }
        if crate::packing::cancelled() {
            return Ok(BridgeRecovery {
                found,
                replayed,
                cancelled: true,
            });
        }

        // The document is about to be swapped for another, which nobody else
        // in a shared project would hear of. Sharing is let go of as it is
        // when a project closes, and starting it again merges with whoever
        // was here.
        crate::api::share::stop(self.id);
        let state = self.state()?;
        let mut state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        // The observer is attached to the old store, so the recovered document
        // is installed *through* it rather than replacing it — otherwise every
        // panel would stop hearing about changes the moment recovery ran.
        // Re-arm the journal on the recovered document *before* installing it.
        // The document's identity changed, so the observer's shared handle now
        // points at the wrong file — and every edit from here is journalled
        // against the recovered document or not at all.
        if let Some(journal) = &journal {
            let _ = journal.keep_first_edits(replayed as usize);
        }
        if let Ok(mut armed) = state.journal.lock() {
            *armed = journal;
        }
        state.store.replace_document(doc);
        state.auto_pack_here = auto_pack_here;
        state.path = saved_at.map(Path::to_path_buf);
        state.media.clear();

        Ok(BridgeRecovery {
            found,
            replayed,
            cancelled: false,
        })
    }
}

pub fn never_saved_left() -> Option<String> {
    let left = crate::never_saved::left_behind()?;
    let start = left.start_file()?.to_string_lossy().into_owned();
    crate::never_saved::keep(left);
    Some(start)
}

pub fn discard_never_saved() {
    if let Some(left) = crate::never_saved::take() {
        let _ = left.clear();
    }
}

/// Show a finished file in the desktop's own file manager.
///
/// The export dialogue's *Open folder* is the only caller that asks directly;
/// a queued export with that tick set reveals itself as it lands. Returns
/// whether the request was handed over — a machine with no file manager (a
/// headless CI box, most obviously) says no rather than failing, because
/// nothing depends on the window appearing.
#[frb(sync)]
pub fn reveal_in_folder(path: String) -> bool {
    crate::export::reveal_in_folder(&path)
}
