//! Resolve borrows the Viewer's existing renderer and frame tiers. No renderer,
//! frame cache or project snapshot is owned by this transport.
use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        System::Memory::{
            CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE,
            MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
        },
    },
};

// One transient delivery surface per connection, sized to the current preview.
// The next request acknowledges that the client has finished reading it.
#[cfg(windows)]
struct Transfer {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    name: String,
    size: usize,
}
#[cfg(windows)]
impl Transfer {
    fn new(size: usize) -> std::io::Result<Self> {
        let name = format!(
            "Local\\LumitPreview-{}",
            lumit_peer::Token::generate()
                .map_err(std::io::Error::other)?
                .as_name()
        );
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a private, pagefile-backed section of exactly `size` bytes;
        // the handle and mapped view stay owned until Drop.
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size as u32,
                PCWSTR(wide.as_ptr()),
            )
        }
        .map_err(std::io::Error::other)?;
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, size) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self {
            handle,
            view,
            name,
            size,
        })
    }
}
#[cfg(windows)]
impl Drop for Transfer {
    fn drop(&mut self) {
        // SAFETY: both resources belong exclusively to this connection.
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

pub(crate) enum Preview {
    Memory(u32, u32, Vec<u8>),
    #[cfg(all(windows, feature = "desktop-vulkan"))]
    Shared(u32, u32, Box<lumit_render::resolve_vulkan::Picture>),
}

#[frb(ignore)]
pub(crate) struct Request {
    pub composition: String,
    pub seconds: f64,
    pub gpu: bool,
    pub end: Option<f64>,
    pub reply: mpsc::SyncSender<Result<Preview, String>>,
}

pub(super) fn frame(
    state: &mut WorkerState,
    name: &str,
    seconds: f64,
    gpu: bool,
    end: Option<f64>,
) -> Result<Preview, String> {
    let (document, _) = presentation::current(&state.project).ok_or("The Lumit project closed.")?;
    let id = uuid::Uuid::try_parse(name).ok();
    let matches: Vec<_> = document
        .project_compositions()
        .filter(|c| Some(c.id) == id || c.name == name)
        .collect();
    let [comp] = matches.as_slice() else {
        return Err("Choose one uniquely named Lumit composition.".into());
    };
    if let Some(end) = end {
        if !end.is_finite() || end <= 0.0 || end > 1e9 {
            return Err("Invalid Resolve clip end.".into());
        }
        let duration =
            lumit_core::time::Rational::new((end * 705_600_000.0).round() as i64, 705_600_000)
                .map_err(|e| e.to_string())?;
        if comp.duration.0 != duration {
            CompositionReference {
                project: state.project.id,
                id: comp.id,
            }
            .commit(lumit_core::ops::Op::SetCompSettings {
                comp: comp.id,
                name: comp.name.clone(),
                width: comp.width,
                height: comp.height,
                frame_rate: comp.frame_rate,
                duration: lumit_core::time::Duration(duration),
                background: comp.background,
            })
            .map_err(|e| e.to_string())?;
            // Re-read the edited document once, then use the ordinary viewer path.
            return frame(state, name, seconds, gpu, None);
        }
    }
    if !seconds.is_finite() {
        return Err("Invalid frame time.".into());
    }
    if seconds < 0.0 || seconds >= comp.duration.0.to_f64() {
        return Ok(Preview::Memory(1, 1, vec![0; 4]));
    }
    // Hold the frame containing this moment when Resolve and Lumit use
    // different rates. The tiny tolerance covers the host's floating time.
    let frame = (seconds * comp.frame_rate.fps() + 1e-7).floor() as u64;
    state.last_request = std::time::Instant::now();
    let id = comp.id;
    let scale = state.resolve_scales.get(&id).copied().unwrap_or(1.0);
    let view = state.serve_active();
    look_at(state, view);
    let document = viewed_through(state.prefix.clone(), state.camera_view(), document);
    state.fill_at = Some((
        CompositionReference {
            project: state.project.id,
            id,
        },
        frame,
        scale,
    ));
    state.fill_exhausted = false;
    let bgra = zero_copy_wants_bgra();
    let prepared = prepare_frame(
        state,
        &document,
        id,
        frame,
        still_quality(scale),
        bgra,
        true,
    )?;
    let (width, height) = prepared.size();
    if u64::from(width) * u64::from(height) * 4 > 256 << 20 {
        return Err("Preview exceeds the transfer limit.".into());
    }
    #[cfg(all(windows, feature = "desktop-vulkan"))]
    if gpu {
        return Ok(Preview::Shared(
            width,
            height,
            Box::new(state.renderer.export_resolve_frame(&prepared)?),
        ));
    }
    if gpu {
        return Err("This Lumit build does not support GPU frame delivery.".into());
    }
    let (_, _, mut pixels) = state
        .renderer
        .read_back_prepared(&prepared)
        .ok_or("Could not read the Lumit preview.")?;
    if bgra {
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    Ok(Preview::Memory(width, height, pixels))
}

fn text(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut size = [0; 4];
    stream.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if size > 32768 {
        return Err(std::io::Error::other("Text exceeds the protocol limit."));
    }
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(std::io::Error::other)
}

fn serve(mut stream: TcpStream, project: ProjectReference, token: String) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    if text(&mut stream)? != token {
        return Err(std::io::Error::other("Invalid link token."));
    }
    let mut word = [0; 4];
    stream.read_exact(&mut word)?;
    let protocol = if cfg!(windows) { 4 } else { 3 };
    if u32::from_le_bytes(word) != protocol {
        return Err(std::io::Error::other("Update Lumit and the OFX together."));
    }
    #[cfg(windows)]
    let mut transfer: Option<Transfer> = None;
    #[cfg(all(windows, feature = "desktop-vulkan"))]
    let mut lease: Option<Box<lumit_render::resolve_vulkan::Picture>> = None;
    loop {
        // Probe before consuming a packet, so an idle timeout cannot discard
        // half a length prefix and desynchronise the next frame request.
        let mut probe = [0];
        match stream.peek(&mut probe) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) && project.state().is_ok() =>
            {
                continue
            }
            Err(e) => return Err(e),
        }
        stream.read_exact(&mut word)?;
        let command = u32::from_le_bytes(word);
        #[cfg(all(windows, feature = "desktop-vulkan"))]
        drop(lease.take());
        if command == 1 {
            let document = measure_document(&project)
                .ok_or_else(|| std::io::Error::other("Project closed."))?;
            let mut payload = Vec::new();
            let mut count = 0;
            for comp in document.project_compositions() {
                payload.extend_from_slice(comp.id.to_string().as_bytes());
                payload.extend_from_slice(&(comp.name.len() as u32).to_le_bytes());
                payload.extend_from_slice(comp.name.as_bytes());
                count += 1;
                if payload.len() > 1 << 20 {
                    return Err(std::io::Error::other("Composition list is too large."));
                }
            }
            for value in [
                0x33524d4c,
                2,
                count,
                0,
                payload.len() as u32,
                payload.len() as u32,
            ] {
                stream.write_all(&value.to_le_bytes())?;
            }
            stream.write_all(&payload)?;
            continue;
        }
        if !matches!(command, 0 | 2 | 4..=7) {
            return Err(std::io::Error::other("Unknown preview request."));
        }
        let composition = text(&mut stream)?;
        let mut time = [0; 8];
        stream.read_exact(&mut time)?;
        let end = if matches!(command, 4 | 5 | 7) {
            let mut bytes = [0; 8];
            stream.read_exact(&mut bytes)?;
            Some(f64::from_le_bytes(bytes))
        } else {
            None
        };
        let (reply, receiver) = mpsc::sync_channel(1);
        {
            let owner = project.state().map_err(std::io::Error::other)?;
            let owner = owner
                .read()
                .map_err(|_| std::io::Error::other("Project lock failed."))?;
            let sender = owner
                .sender
                .as_ref()
                .ok_or_else(|| std::io::Error::other("Preview worker stopped."))?;
            sender
                .send(WorkerRequest::ResolveFrame(Request {
                    composition,
                    seconds: f64::from_le_bytes(time),
                    gpu: matches!(command, 2 | 5..=7),
                    end,
                    reply,
                }))
                .map_err(|_| std::io::Error::other("Preview worker stopped."))?;
        }
        let result = receiver
            .recv_timeout(Duration::from_secs(10))
            .map_err(std::io::Error::other)?;
        let (status, width, height, bytes) = match result {
            Ok(Preview::Memory(w, h, bytes)) => (0u32, w, h, bytes),
            #[cfg(all(windows, feature = "desktop-vulkan"))]
            Ok(Preview::Shared(w, h, picture)) => {
                let bytes = picture
                    .descriptor()
                    .into_iter()
                    .take(if command >= 6 { 5 } else { 3 })
                    .flat_map(u64::to_le_bytes)
                    .collect();
                lease = Some(picture);
                (3u32, w, h, bytes)
            }
            Err(error) => (1, 0, 0, error.into_bytes()),
        };
        #[cfg(windows)]
        let payload = if status == 0 {
            if transfer.as_ref().is_none_or(|t| t.size != bytes.len()) {
                transfer = Some(Transfer::new(bytes.len())?);
            }
            let surface = transfer
                .as_ref()
                .ok_or_else(|| std::io::Error::other("No delivery surface."))?;
            // SAFETY: this section has exactly the validated frame size. The
            // client asks again only after copying the previous frame out.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    bytes.as_ptr(),
                    surface.view.Value.cast::<u8>(),
                    bytes.len(),
                );
            }
            surface.name.as_bytes()
        } else {
            &bytes
        };
        #[cfg(not(windows))]
        let payload = &bytes;
        for value in [
            0x33524d4c,
            status,
            width,
            height,
            if status == 3 {
                width * height * 4
            } else {
                bytes.len() as u32
            },
            payload.len() as u32,
        ] {
            stream.write_all(&value.to_le_bytes())?;
        }
        stream.write_all(payload)?;
    }
}

// Whether the Settings switch has added the Resolve menu command, which it does
// with the plugin. Without it nothing can connect.
fn installed() -> bool {
    #[cfg(windows)]
    let scripts = std::env::var_os("APPDATA").map(|folder| {
        std::path::PathBuf::from(folder)
            .join("Blackmagic Design/DaVinci Resolve/Support/Fusion/Scripts")
    });
    #[cfg(not(windows))]
    let scripts = std::env::var_os("HOME").map(|folder| {
        std::path::PathBuf::from(folder)
            .join("Library/Application Support/Blackmagic Design/DaVinci Resolve/Fusion/Scripts")
    });
    scripts.is_some_and(|scripts| {
        scripts
            .join("Utility/Create Lumit Composition.lua")
            .is_file()
    })
}

fn folder() -> std::io::Result<std::path::PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Library/Application Support"));
    Ok(base
        .ok_or_else(|| std::io::Error::other("No local app data folder."))?
        .join("Lumit/Resolve Preview"))
}

// The process record, removed however the listener stops.
struct Written(std::path::PathBuf);
impl Drop for Written {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Connected(Arc<AtomicUsize>);
impl Drop for Connected {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn publish(
    folder: &Path,
    record: &Path,
    contents: &str,
    saved: &Path,
    identity: uuid::Uuid,
) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    if std::fs::read_to_string(record).unwrap_or_default() != contents {
        std::fs::write(record, contents)?;
    }
    // One last-known location per document, retained when the editor
    // closes. Live connections still use the process-scoped record.
    let location = folder.join(format!("{identity}.location"));
    let previous = std::fs::read_to_string(&location).unwrap_or_default();
    let mut paths = vec![saved.to_string_lossy().into_owned()];
    for path in previous.lines() {
        if !path.is_empty() && !paths.iter().any(|p| p == path) {
            paths.push(path.to_owned());
        }
    }
    std::fs::write(location, paths.join("\n"))
}

fn endpoint(project: &ProjectReference, folder: &Path) -> std::io::Result<()> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let written = Written(folder.join(format!("{}-{}.txt", std::process::id(), project.id)));
    let token = lumit_peer::Token::generate()
        .map_err(std::io::Error::other)?
        .as_name();
    let mut published = String::new();
    let mut unwritten: Option<Instant> = None;
    let mut unheard = false;
    let connections = Arc::new(AtomicUsize::new(0));
    while let Ok(owner) = project.state() {
        let saved = owner
            .read()
            .ok()
            .and_then(|s| s.path.clone().map(|path| (path, s.store.snapshot().id)));
        drop(owner);
        if let Some((saved, identity)) = saved {
            let contents = format!(
                "{}\n{}\n{}\n{}\n{}\n",
                port,
                token,
                std::process::id(),
                saved.display(),
                identity
            );
            let due = unwritten.is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
            if contents != published && due {
                match publish(folder, &written.0, &contents, &saved, identity) {
                    Ok(()) => {
                        published = contents;
                        unwritten = None;
                    }
                    Err(error) => {
                        if unwritten.is_none() {
                            note!("Resolve preview endpoint: {error}");
                        }
                        unwritten = Some(Instant::now());
                    }
                }
            }
        }
        match listener.accept() {
            Ok((stream, _)) if connections.load(Ordering::Relaxed) < 8 => {
                connections.fetch_add(1, Ordering::Relaxed);
                let connected = Connected(connections.clone());
                let (project, token) = (project.clone(), token.clone());
                let _ = std::thread::Builder::new().spawn(move || {
                    let _connected = connected;
                    let _ = serve(stream, project, token);
                });
            }
            Ok(_) => {}
            Err(error) => {
                if error.kind() != std::io::ErrorKind::WouldBlock && !unheard {
                    note!("Resolve preview endpoint: {error}");
                    unheard = true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    Ok(())
}

pub(super) fn start(project: ProjectReference) {
    if !installed() {
        return;
    }
    // Only this user's loopback endpoint is published. Connections never keep
    // the project's worker sender alive while idle, so closing a project frees
    // its renderer normally.
    std::thread::spawn(move || {
        if let Err(error) = folder().and_then(|folder| endpoint(&project, &folder)) {
            note!("Resolve preview endpoint: {error}");
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    fn frame(
        state: &mut WorkerState,
        name: &str,
        seconds: f64,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        match super::frame(state, name, seconds, false, None)? {
            Preview::Memory(w, h, bytes) => Ok((w, h, bytes)),
            #[cfg(all(windows, feature = "desktop-vulkan"))]
            Preview::Shared(..) => Err("Expected CPU pixels".into()),
        }
    }
    #[test]
    fn resolve_reads_the_viewers_frame_and_half_resolution_cache() {
        let _cache = crate::framecache::test_guard();
        let (project, comp) = super::super::tests::project_with_solid_of(30);
        let mut state = super::super::tests::worker_state(project.clone()).expect("GPU renderer");
        let (document, _) = presentation::current(&project).expect("document");
        let bgra = zero_copy_wants_bgra();
        let prepared = prepare_frame(
            &mut state,
            &document,
            comp,
            0,
            still_quality(1.0),
            bgra,
            true,
        )
        .expect("viewer frame");
        let (_, _, mut expected) = state
            .renderer
            .read_back_prepared(&prepared)
            .expect("viewer pixels");
        if bgra {
            for pixel in expected.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        let hits = state.renderer.frame_texture_hits();
        let (width, height, pixels) =
            frame(&mut state, &comp.to_string(), 0.0).expect("Resolve frame");
        assert_eq!((width, height), (64, 32));
        assert_eq!(pixels, expected);
        assert!(
            state.renderer.frame_texture_hits() > hits,
            "must reuse the Viewer's texture"
        );
        state.resolve_scales.insert(comp, 0.5);
        let (width, height, _) = frame(&mut state, "Scene", 0.0).expect("half preview");
        assert_eq!((width, height), (32, 16));
        frame(&mut state, "Scene", 0.5 / 30.0).expect("between frame boundaries");
        assert_eq!(state.fill_at.as_ref().expect("anchor").1, 0);
        assert!(state.last_shown.is_none(), "the Viewer never moved");
        assert_eq!(
            frame(&mut state, "Scene", -1.0).expect("outside comp").2,
            vec![0; 4]
        );
        assert!(frame(&mut state, "missing", 0.0).is_err());
        assert!(frame(&mut state, "Scene", f64::NAN).is_err());
        #[cfg(all(windows, feature = "desktop-vulkan"))]
        if !state.renderer.software() {
            let hits = state.renderer.frame_texture_hits();
            match super::frame(&mut state, "Scene", 0.0, true, None).expect("GPU delivery") {
                Preview::Shared(w, h, handle) => {
                    assert_eq!((w, h), (32, 16));
                    assert_ne!(handle.descriptor()[0], 0);
                }
                Preview::Memory(..) => panic!("GPU delivery read back to CPU"),
            }
            assert!(state.renderer.frame_texture_hits() > hits);
        }
        let reference = CompositionReference {
            project: project.id,
            id: comp,
        };
        let before = reference.composition().expect("composition");
        super::frame(&mut state, "Scene", -1.0, false, Some(2.0)).expect("match end");
        let after = reference.composition().expect("matched composition");
        assert_eq!(after.duration.0.to_f64(), 2.0);
        assert_eq!(
            serde_json::to_value(&before.layers).unwrap(),
            serde_json::to_value(&after.layers).unwrap()
        );
        let revision = project.state().unwrap().read().unwrap().store.revision();
        super::frame(&mut state, "Scene", -1.0, false, Some(2.0)).expect("unchanged end");
        assert_eq!(
            project.state().unwrap().read().unwrap().store.revision(),
            revision
        );
        assert!(super::frame(&mut state, "Scene", -1.0, false, Some(f64::NAN)).is_err());
        project.undo().expect("undo duration");
        assert_eq!(reference.composition().unwrap().duration, before.duration);
        project.close().expect("close");
    }

    #[test]
    fn a_place_that_cannot_be_written_does_not_end_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("links");
        let project = crate::api::state::LumitBridgeState::new_project(None).unwrap();
        let comp = project.new_composition("Scene".into(), None).unwrap();
        let saved = dir.path().join("scene.lum").to_string_lossy().into_owned();
        project.save(saved).unwrap();
        let identity = project.state().unwrap().read().unwrap().store.snapshot().id;
        let location = folder.join(format!("{identity}.location"));
        std::fs::create_dir_all(&location).unwrap();
        let record = folder.join(format!("{}-{}.txt", std::process::id(), project.id));

        let soon = |done: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !done() {
                if started.elapsed() > Duration::from_secs(5) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            true
        };
        std::thread::scope(|scope| {
            let link = scope.spawn(|| endpoint(&project, &folder));
            let compositions = || {
                let record = std::fs::read_to_string(&record).ok()?;
                let mut lines = record.lines();
                let port: u16 = lines.next()?.parse().ok()?;
                let token = lines.next()?;
                let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).ok()?;
                stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
                let protocol: u32 = if cfg!(windows) { 4 } else { 3 };
                let mut asked = (token.len() as u32).to_le_bytes().to_vec();
                asked.extend(token.as_bytes());
                asked.extend(protocol.to_le_bytes());
                asked.extend(1u32.to_le_bytes());
                stream.write_all(&asked).ok()?;
                let mut header = [0; 24];
                stream.read_exact(&mut header).ok()?;
                let mut answer = vec![0; 36];
                stream.read_exact(&mut answer).ok()?;
                String::from_utf8(answer).ok()
            };
            let answered = soon(&|| compositions() == Some(comp.id.to_string()));
            let _ = std::fs::remove_dir(&location);
            let remembered = soon(&|| location.is_file());
            project.close().unwrap();
            link.join().unwrap().unwrap();
            assert!(answered, "the link ended");
            assert!(remembered, "the place was not written once it could be");
        });
        assert!(!record.exists());
    }

    #[test]
    fn a_connection_that_ends_early_leaves_its_place() {
        let connections = Arc::new(AtomicUsize::new(1));
        let connected = Connected(connections.clone());
        let ended = std::thread::spawn(move || {
            let _connected = connected;
            panic!("a connection that ends early");
        });
        assert!(ended.join().is_err());
        assert_eq!(connections.load(Ordering::Relaxed), 0);
    }
}
