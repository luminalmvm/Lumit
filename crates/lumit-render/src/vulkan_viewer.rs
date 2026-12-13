use lumit_gpu::pipeline_cache::DevicePipelines as _;
use ash::vk::{self, Handle};
use lumit_gpu::GpuContext;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
// Flutter holds the token. Closing a viewer makes it unresolvable immediately,
// while Skia keeps independent leases on images already submitted to the GPU.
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

pub struct StagedFrame {
    token: u64,
    frame: Arc<Published>,
    complete: Arc<AtomicBool>,
}

impl StagedFrame {
    pub fn is_ready(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }
}
struct Mailbox {
    reads: AtomicU64,
    state: Mutex<MailboxState>,
}

struct MailboxState {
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
        let interval_micros = frames.clone().next().map(|previous| {
            last.saturating_duration_since(previous)
                .max(idle)
                .as_micros() as u64
        });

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
    let mailbox = MAILBOXES.lock().ok()?.get(&token)?.upgrade()?;
    let frame = {
        let mut state = mailbox.state.lock().ok()?;
        let frame = state.latest.clone()?;
        state.sampled(frame.ready, Instant::now());
        frame
    };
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

/// The native raster queue can keep sampling after a view is closed. While
/// any publication is live, scopes and backups must also use a sampled view.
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
        // A sampled use records the producer-to-reader barrier in wgpu's own
        // tracker. The native consumer sees exactly this final layout and only
        // samples the image. Its release makes the allocation reusable.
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
            state: Mutex::new(MailboxState {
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
        // Skia consumes encoded display bytes. The Vulkan view stays UNORM
        // even when the compositor wrote through an sRGB attachment.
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
        // The display texture allows an UNORM view of its encoded bytes. The
        // lease holds the same Arc as the frame cache and its upload pool.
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
        ctx.submit_viewer_release(cmd.finish());
        self.value = ready;
        let submitted = Arc::clone(&self.timeline);
        let complete = Arc::new(AtomicBool::new(false));
        let signalled = Arc::clone(&complete);
        ctx.queue.on_submitted_work_done(move || {
            signalled.store(true, Ordering::Release);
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
            token: self.token,
            frame,
            complete,
        })
    }

    pub(crate) fn show(&self, staged: StagedFrame) -> Result<u64, String> {
        if staged.token != self.token {
            return Err("staged picture belongs to an earlier viewer".into());
        }
        let mut state = self
            .mailbox
            .state
            .lock()
            .map_err(|_| "viewer mailbox unavailable")?;
        if state
            .latest
            .as_ref()
            .is_some_and(|latest| latest.ready >= staged.frame.ready)
        {
            return Err("a newer picture is already published".into());
        }
        state.latest = Some(staged.frame);
        Ok(self.token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_pacing_keeps_short_hitches_after_good_frames_resume() {
        let mut state = MailboxState {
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
        assert_eq!(pacing.interval_micros, Some(20_000));
        assert_eq!(pacing.peak_micros, 60_000);
        let stalled = state.pacing(1, start + Duration::from_millis(1_200));
        assert_eq!(stalled.interval_micros, Some(1_080_000));
        assert_eq!(stalled.peak_micros, 1_080_000);
    }

    #[test]
    #[ignore = "requires a Vulkan device with timeline semaphores"]
    fn native_viewer_leases_the_original_display_images() {
        let ctx = GpuContext::headless().unwrap();
        let colours = lumit_gpu::ColourEngine::new(&ctx);
        let mut viewer = Viewer::new(&ctx).unwrap();
        let mut held = Vec::new();
        let mut readers = Readers::default();
        for (i, code) in [23u8, 120, 199, 61, 243].into_iter().enumerate() {
            let rgba: Vec<_> = (0..256u16)
                .flat_map(|x| [x as u8, code, 255 - x as u8, x as u8])
                .collect();
            let bgra = i % 2 != 0;
            let prepared = if i < 2 {
                colours.upload_display8(&ctx, &rgba, 32, 8, bgra).unwrap()
            } else {
                let srgb = colours.upload_srgb8(&ctx, &rgba, 32, 8);
                let linear = colours.linearise(&ctx, &srgb);
                if bgra {
                    colours.display_bgra(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL)
                } else {
                    colours.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL)
                }
            };
            let reference = colours.readback8(&ctx, &prepared).unwrap();
            let prepared = Arc::new(prepared);
            let staged = viewer.stage(&ctx, &prepared, &mut readers).unwrap();
            let shown = viewer.mailbox.state.lock().unwrap().latest.clone();
            assert_ne!(shown.map(|frame| frame.image), Some(staged.frame.image));
            ctx.settle();
            assert!(staged.is_ready());
            let token = viewer.show(staged).unwrap();
            let lease = acquire(token).unwrap();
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
                    .as_hal::<wgpu::hal::api::Vulkan, _, _>(|t| t.unwrap().raw_handle().as_raw())
            };
            assert_eq!(lease.info.image, raw);
            held.push((lease, token, reference));
        }
        let token = held[0].1;
        assert_eq!(frame_reads(token), 5);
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
            unsafe { timeline.device.wait_semaphores(&wait, 5_000_000_000) }.unwrap();
            assert_eq!(
                colours
                    .readback8(&ctx, &colours.snapshot_display(&ctx, &publication.texture))
                    .unwrap(),
                reference
            );
        }
    }
}
