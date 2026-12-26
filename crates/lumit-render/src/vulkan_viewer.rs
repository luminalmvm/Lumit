use crate::profile::viewer::mark;
use ash::vk::{self, Handle};
use lumit_gpu::pipeline_cache::DevicePipelines as _;
use lumit_gpu::GpuContext;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
static MAILBOXES: LazyLock<Mutex<HashMap<u64, Weak<Mailbox>>>> = LazyLock::new(Default::default);

struct Timeline {
    _owner: wgpu::Device,
    device: ash::Device,
    semaphore: vk::Semaphore,
}
impl Drop for Timeline {
    fn drop(&mut self) {
        // SAFETY: both submitted producers and acquired consumers hold a share.
        #[allow(unsafe_code)]
        unsafe {
            self.device.destroy_semaphore(self.semaphore, None)
        };
    }
}
struct Published {
    texture: Arc<wgpu::Texture>,
    image: u64,
    format: u32,
    timeline: Arc<Timeline>,
    ready: u64,
}

#[derive(Default)]
struct Completion {
    done: AtomicBool,
    presenter: OnceLock<std::thread::Thread>,
}

pub struct StagedFrame {
    mailbox: Weak<Mailbox>,
    token: u64,
    frame: Arc<Published>,
    complete: Arc<Completion>,
}

impl StagedFrame {
    pub fn wait_for_viewer(&self, timeout: Duration, cancelled: impl Fn() -> bool) -> bool {
        if !self.is_ready() {
            self.complete.presenter.get_or_init(std::thread::current);
            while !self.is_ready() {
                if cancelled() {
                    return false;
                }
                std::thread::park_timeout(Duration::from_millis(5));
            }
            if cancelled() {
                return false;
            }
        }
        let Some(mailbox) = self.mailbox.upgrade() else {
            return true;
        };
        let mut started = None;
        while let Ok(state) = mailbox.state.lock() {
            if !matches!(state.delivery, Delivery::Pending) {
                break;
            }
            let start = started.get_or_insert_with(Instant::now);
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                break;
            }
            drop(
                mailbox
                    .acquired
                    .wait_timeout(state, remaining.min(Duration::from_millis(5))),
            );
            if cancelled() {
                return false;
            }
        }
        if let Some(start) = started {
            mark(
                "viewer_wait",
                self.token,
                self.frame.ready,
                start.elapsed().as_micros() as u64,
            );
        }
        true
    }

    pub fn publish(self) -> Result<u64, String> {
        let mailbox = self.mailbox.upgrade().ok_or("viewer no longer exists")?;
        let mut state = mailbox
            .state
            .lock()
            .map_err(|_| "viewer mailbox unavailable")?;
        if state
            .latest
            .as_ref()
            .is_some_and(|latest| latest.ready >= self.frame.ready)
        {
            return Err("a newer picture is already published".into());
        }
        let ready = self.frame.ready;
        state.delivery = match state.delivery {
            Delivery::Acquired => Delivery::Pending,
            _ => Delivery::Idle,
        };
        let previous = state.latest.replace(self.frame);
        drop(state);
        mark("publish", self.token, ready, 0);
        drop(previous);
        Ok(self.token)
    }

    pub fn is_ready(&self) -> bool {
        self.complete.done.load(Ordering::Acquire)
    }
}
struct Mailbox {
    reads: AtomicU64,
    acquired: Condvar,
    state: Mutex<MailboxState>,
}

enum Delivery {
    Idle,
    Pending,
    Acquired,
}

struct MailboxState {
    delivery: Delivery,
    latest: Option<Arc<Published>>,
    samples: VecDeque<(u64, Instant)>,
}

const PACING_SAMPLES: usize = 512;

impl MailboxState {
    fn sampled(&mut self, ready: u64, now: Instant) {
        if self
            .samples
            .back()
            .is_some_and(|(previous, _)| ready <= *previous)
        {
            return;
        }
        if self.samples.len() == PACING_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((ready, now));
    }

    fn pacing(&self, after: u64, now: Instant) -> ViewerFramePacing {
        let latest = self.samples.back().map_or(0, |(ready, _)| *ready);
        let mut frames = self
            .samples
            .iter()
            .rev()
            .take_while(|(ready, _)| *ready > after)
            .map(|&(_, at)| at);
        let Some(last) = frames.next() else {
            return ViewerFramePacing {
                latest,
                interval_micros: None,
                peak_micros: 0,
            };
        };
        let idle = now.saturating_duration_since(last);
        let mut oldest = last;
        let mut count = 0u64;
        for previous in frames.clone() {
            oldest = previous;
            count += 1;
            if now.saturating_duration_since(previous) >= Duration::from_secs(1) {
                break;
            }
        }
        let span = last.saturating_duration_since(oldest).as_micros() as u64;
        let interval_micros = if let Some(average) = span.checked_div(count) {
            let overdue = (idle.as_micros() as u64).saturating_sub(average);
            span.saturating_add(overdue).checked_div(count)
        } else if idle >= Duration::from_secs(1) {
            Some(idle.as_micros() as u64)
        } else {
            None
        };

        let mut peak = idle;
        let mut newer = last;
        for older in frames {
            if now.saturating_duration_since(newer) > Duration::from_secs(2) {
                break;
            }
            peak = peak.max(newer.saturating_duration_since(older));
            newer = older;
        }
        ViewerFramePacing {
            latest,
            interval_micros,
            peak_micros: peak.as_micros() as u64,
        }
    }
}

pub struct ViewerFramePacing {
    pub latest: u64,
    pub interval_micros: Option<u64>,
    pub peak_micros: u64,
}

#[repr(C)]
pub struct DesktopImageInfo {
    pub image: u64,
    pub timeline: u64,
    pub ready: u64,
    pub width: u32,
    pub height: u32,
    pub format: u32,
}

pub struct DesktopImageLease {
    _published: Arc<Published>,
    pub info: DesktopImageInfo,
}
pub fn acquire(token: u64) -> Option<DesktopImageLease> {
    acquire_after(token, 0)
}

pub fn acquire_after(token: u64, after: u64) -> Option<DesktopImageLease> {
    let mailbox = MAILBOXES.lock().ok()?.get(&token)?.upgrade()?;
    let frame = {
        let mut state = mailbox.state.lock().ok()?;
        let latest = state.latest.as_ref()?;
        if latest.ready <= after {
            return None;
        }
        let device = latest.timeline.device.handle().as_raw();
        if !lumit_gpu::desktop_device::window_draws_on(device) {
            return None;
        }
        let frame = Arc::clone(latest);
        let waiting = matches!(state.delivery, Delivery::Pending);
        state.delivery = Delivery::Acquired;
        drop(state);
        if waiting {
            mailbox.acquired.notify_one();
        }
        frame
    };
    mark("acquire", token, frame.ready, 0);
    let info = DesktopImageInfo {
        image: frame.image,
        format: frame.format,
        timeline: frame.timeline.semaphore.as_raw(),
        ready: frame.ready,
        width: frame.texture.width(),
        height: frame.texture.height(),
    };
    mailbox.reads.fetch_add(1, Ordering::Relaxed);
    Some(DesktopImageLease {
        _published: frame,
        info,
    })
}

pub fn frame_event(token: u64, ready: u64, kind: u32, micros: u64, acquire_us: u64) {
    match kind {
        0 => {
            let now = Instant::now();
            let mailbox = MAILBOXES
                .lock()
                .ok()
                .and_then(|map| map.get(&token).and_then(Weak::upgrade));
            let Some(mailbox) = mailbox else { return };
            let Ok(mut state) = mailbox.state.lock() else {
                return;
            };
            if state
                .samples
                .back()
                .is_some_and(|(previous, _)| *previous >= ready)
                || state
                    .latest
                    .as_ref()
                    .is_none_or(|latest| ready > latest.ready)
            {
                return;
            }
            state.sampled(ready, now);
            drop(state);
            mark("present", token, ready, micros);
            mark("swap_acquire", token, ready, acquire_us);
        }
        1 => mark("discard", token, ready, micros),
        2 => mark("image_wait_submit", token, ready, micros),
        3 => mark("release_wait", token, ready, micros),
        _ => {}
    }
}

pub fn frame_reads(token: u64) -> u64 {
    MAILBOXES
        .lock()
        .ok()
        .and_then(|map| map.get(&token).and_then(Weak::upgrade))
        .map_or(0, |mailbox| mailbox.reads.load(Ordering::Relaxed))
}

pub fn frame_pacing(token: u64, after: Option<u64>) -> Option<ViewerFramePacing> {
    let mailbox = MAILBOXES.lock().ok()?.get(&token)?.upgrade()?;
    let state = mailbox.state.lock().ok()?;
    let latest = state.samples.back().map_or(0, |(ready, _)| *ready);
    Some(state.pacing(after.unwrap_or(latest), Instant::now()))
}

#[derive(Default)]
pub(crate) struct Readers(Vec<Weak<Published>>);
impl Readers {
    pub(crate) fn contains(&self, texture: &Arc<wgpu::Texture>) -> bool {
        self.0
            .iter()
            .filter_map(Weak::upgrade)
            .any(|frame| Arc::ptr_eq(texture, &frame.texture))
    }
}

pub(crate) struct Viewer {
    token: u64,
    mailbox: Arc<Mailbox>,
    timeline: Arc<Timeline>,
    value: u64,
    sample: wgpu::ComputePipeline,
}
impl Drop for Viewer {
    fn drop(&mut self) {
        if let Ok(mut map) = MAILBOXES.lock() {
            map.remove(&self.token);
        }
    }
}
impl Viewer {
    pub(crate) fn new(ctx: &GpuContext) -> Result<Self, String> {
        // SAFETY: the retained device owns the semaphore for the lease lifetime.
        #[allow(unsafe_code)]
        let timeline = unsafe {
            ctx.device.as_hal::<wgpu::hal::api::Vulkan, _, _>(|hal| {
                let hal = hal.ok_or("Vulkan viewer device unavailable")?;
                let device = hal.raw_device().clone();
                if !lumit_gpu::desktop_device::window_draws_on(device.handle().as_raw()) {
                    return Err("the window draws on another device".to_string());
                }
                let mut ty = vk::SemaphoreTypeCreateInfo::default()
                    .semaphore_type(vk::SemaphoreType::TIMELINE);
                let semaphore = device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None)
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(Arc::new(Timeline {
                    _owner: ctx.device.clone(),
                    device,
                    semaphore,
                }))
            })
        }?;
        let shader = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label:Some("viewer image release"),
            source:wgpu::ShaderSource::Wgsl("@group(0) @binding(0) var frame: texture_2d<f32>; @compute @workgroup_size(1) fn release_image() { _ = textureDimensions(frame); }".into()),
        });
        let sample = ctx
            .device
            .cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("release sampled viewer image"),
                layout: None,
                module: &shader,
                entry_point: Some("release_image"),
                compilation_options: Default::default(),
                cache: None,
            });
        let mailbox = Arc::new(Mailbox {
            reads: AtomicU64::default(),
            acquired: Condvar::new(),
            state: Mutex::new(MailboxState {
                delivery: Delivery::Idle,
                latest: None,
                samples: VecDeque::with_capacity(PACING_SAMPLES),
            }),
        });
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        MAILBOXES
            .lock()
            .map_err(|_| "viewer registry unavailable")?
            .insert(token, Arc::downgrade(&mailbox));
        Ok(Self {
            token,
            mailbox,
            timeline,
            value: 0,
            sample,
        })
    }

    pub(crate) fn stage(
        &mut self,
        ctx: &GpuContext,
        source: &Arc<wgpu::Texture>,
        readers: &mut Readers,
    ) -> Result<StagedFrame, String> {
        let output_format = source.format().remove_srgb_suffix();
        let format = match output_format {
            wgpu::TextureFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
            wgpu::TextureFormat::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
            _ => {
                return Err(format!(
                    "unsupported Vulkan viewer format {:?}",
                    source.format()
                ))
            }
        };
        #[allow(unsafe_code)]
        let image = unsafe {
            source.as_hal::<wgpu::hal::api::Vulkan, _, _>(|t| t.map(|t| t.raw_handle().as_raw()))
        }
        .ok_or("lost Vulkan viewer image")?;
        let view = source.create_view(&Default::default());
        let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer image release"),
            layout: &self.sample.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let mut cmd = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("publish Flutter viewer image"),
            });
        ctx.flush();
        {
            let mut pass = cmd.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("release viewer image to Flutter"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.sample);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        let ready = self
            .value
            .checked_add(1)
            .ok_or("viewer timeline exhausted")?;
        // SAFETY: this publisher is the sole signaler, and the completion
        // callback owns the semaphore until this submission has retired.
        #[allow(unsafe_code)]
        unsafe {
            cmd.as_hal_mut::<wgpu::hal::api::Vulkan, _, _>(|hal| {
                hal.map(|hal| hal.signal_external(self.timeline.semaphore, ready))
            })
        }
        .ok_or("lost Vulkan queue")?;
        let before = wgpu::core::FAILED_SUBMISSIONS.get();
        ctx.submit_viewer_release(cmd.finish());
        if wgpu::core::FAILED_SUBMISSIONS.get() != before {
            return Err("the card refused the Viewer image".into());
        }
        mark("submit", self.token, ready, 0);
        self.value = ready;
        let submitted = Arc::clone(&self.timeline);
        let complete = Arc::new(Completion::default());
        let signalled = Arc::clone(&complete);
        ctx.queue.on_submitted_work_done(move || {
            signalled.done.store(true, Ordering::Release);
            if let Some(presenter) = signalled.presenter.get() {
                presenter.unpark();
            }
            drop(submitted);
        });
        let frame = Arc::new(Published {
            texture: Arc::clone(source),
            image,
            format: format.as_raw() as u32,
            timeline: Arc::clone(&self.timeline),
            ready,
        });
        readers.0.retain(|p| p.strong_count() != 0);
        readers.0.push(Arc::downgrade(&frame));
        Ok(StagedFrame {
            mailbox: Arc::downgrade(&self.mailbox),
            token: self.token,
            frame,
            complete,
        })
    }

    pub(crate) fn show(&self, staged: StagedFrame) -> Result<u64, String> {
        if staged.token != self.token {
            return Err("staged picture belongs to an earlier viewer".into());
        }
        staged.publish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_pacing_keeps_short_hitches_after_good_frames_resume() {
        let mut state = MailboxState {
            delivery: Delivery::Idle,
            latest: None,
            samples: VecDeque::new(),
        };
        let start = Instant::now();
        for (frame, millis) in [(1, 0), (2, 20), (2, 30), (3, 80)] {
            state.sampled(frame, start + Duration::from_millis(millis));
        }
        let hitch = state.pacing(1, start + Duration::from_millis(80));
        assert_eq!(hitch.interval_micros, Some(60_000));
        assert_eq!(
            state
                .pacing(2, start + Duration::from_millis(80))
                .interval_micros,
            None
        );
        for (frame, millis) in [(4, 100), (5, 120)] {
            state.sampled(frame, start + Duration::from_millis(millis));
        }
        let pacing = state.pacing(1, start + Duration::from_millis(130));
        assert_eq!(pacing.latest, 5);
        assert_eq!(pacing.interval_micros, Some(33_333));
        assert_eq!(pacing.peak_micros, 60_000);
        let stalled = state.pacing(1, start + Duration::from_millis(1_200));
        assert_eq!(stalled.interval_micros, Some(1_080_000));
        assert_eq!(stalled.peak_micros, 1_080_000);
    }

    #[test]
    #[ignore = "requires a Vulkan device with timeline semaphores"]
    fn native_viewer_leases_the_original_display_images() -> Result<(), Box<dyn std::error::Error>>
    {
        let ctx = GpuContext::headless()?;
        let colours = lumit_gpu::ColourEngine::new(&ctx);
        let mut viewer = Viewer::new(&ctx)?;
        let mut held = Vec::new();
        let mut readers = Readers::default();
        for (i, code) in [23u8, 120, 199, 61, 243].into_iter().enumerate() {
            let rgba: Vec<_> = (0..256u16)
                .flat_map(|x| [x as u8, code, 255 - x as u8, x as u8])
                .collect();
            let bgra = i % 2 != 0;
            let prepared = if i < 2 {
                colours
                    .upload_display8(&ctx, &rgba, 32, 8, bgra)
                    .ok_or("display upload")?
            } else {
                let srgb = colours.upload_srgb8(&ctx, &rgba, 32, 8);
                let linear = colours.linearise(&ctx, &srgb);
                if bgra {
                    colours.display_bgra(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL)
                } else {
                    colours.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL)
                }
            };
            let reference = colours.readback8(&ctx, &prepared)?;
            let prepared = Arc::new(prepared);
            let staged = viewer.stage(&ctx, &prepared, &mut readers)?;
            let shown = viewer
                .mailbox
                .state
                .lock()
                .map_err(|_| "poisoned mailbox")?
                .latest
                .clone();
            assert_ne!(shown.map(|frame| frame.image), Some(staged.frame.image));
            ctx.settle();
            assert!(staged.is_ready());
            let token = viewer.show(staged)?;
            let after = held
                .last()
                .map_or(0, |(prior, _, _): &(DesktopImageLease, _, _)| {
                    prior.info.ready
                });
            let lease = acquire_after(token, after).ok_or("missing Viewer image")?;
            let reads = frame_reads(token);
            assert!(acquire_after(token, lease.info.ready).is_none());
            assert_eq!(frame_reads(token), reads);
            assert!(held
                .iter()
                .all(|(prior, _, _): &(DesktopImageLease, _, _)| prior.info.image
                    != lease.info.image));
            assert!(Arc::ptr_eq(&lease._published.texture, &prepared));
            assert!(readers.contains(&prepared));
            // SAFETY: the prepared image owns the Vulkan handle throughout this comparison.
            #[allow(unsafe_code)]
            let raw = unsafe {
                prepared
                    .as_hal::<wgpu::hal::api::Vulkan, _, _>(|t| t.map(|t| t.raw_handle().as_raw()))
                    .ok_or("expected Vulkan")?
            };
            assert_eq!(lease.info.image, raw);
            held.push((lease, token, reference));
        }
        let token = held[0].1;
        assert_eq!(frame_reads(token), 5);
        assert_eq!(
            frame_pacing(token, Some(0))
                .ok_or("missing presentation timing")?
                .latest,
            0
        );
        frame_event(token, held[0].0.info.ready, 1, 1, 0);
        assert_eq!(
            frame_pacing(token, Some(0))
                .ok_or("missing presentation timing")?
                .latest,
            0
        );
        let shown = held[2].0.info.ready;
        frame_event(token, shown, 0, 1, 0);
        frame_event(token, shown, 0, 1, 0);
        frame_event(token, held[1].0.info.ready, 0, 1, 0);
        let pacing = frame_pacing(token, Some(0)).ok_or("missing presentation timing")?;
        assert_eq!(pacing.latest, shown);
        assert!(pacing.interval_micros.is_none());
        drop(viewer);
        assert!(acquire(token).is_none());
        for (lease, _, reference) in held {
            let publication = &lease._published;
            let timeline = &publication.timeline;
            let sem = [timeline.semaphore];
            let values = [lease.info.ready];
            let wait = vk::SemaphoreWaitInfo::default()
                .semaphores(&sem)
                .values(&values);
            #[allow(unsafe_code)]
            unsafe { timeline.device.wait_semaphores(&wait, 5_000_000_000) }
                .map_err(|e| format!("waiting on publication: {e:?}"))?;
            assert_eq!(
                colours.readback8(&ctx, &colours.snapshot_display(&ctx, &publication.texture))?,
                reference
            );
        }
        Ok(())
    }
}
