use ash::vk::{self, Handle};
use lumit_gpu::GpuContext;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};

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
struct Image {
    texture: wgpu::Texture,
    image: u64,
    format: u32,
}
struct Published {
    image: Arc<Image>,
    timeline: Arc<Timeline>,
    ready: u64,
}
struct Mailbox {
    reads: AtomicU64,
    latest: Mutex<Option<Arc<Published>>>,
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
    let frame = mailbox.latest.lock().ok()?.clone()?;
    let info = DesktopImageInfo {
        image: frame.image.image,
        format: frame.image.format,
        timeline: frame.timeline.semaphore.as_raw(),
        ready: frame.ready,
        width: frame.image.texture.width(),
        height: frame.image.texture.height(),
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

pub(crate) struct Viewer {
    token: u64,
    mailbox: Arc<Mailbox>,
    timeline: Arc<Timeline>,
    images: Vec<Arc<Image>>,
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
        // A sampled use records the transfer-to-reader barrier in wgpu's own
        // tracker. The native consumer sees exactly this final layout and only
        // samples the image. Its release makes the allocation reusable.
        let shader = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label:Some("viewer image release"),
            source:wgpu::ShaderSource::Wgsl("@group(0) @binding(0) var frame: texture_2d<f32>; @compute @workgroup_size(1) fn release_image() { _ = textureDimensions(frame); }".into()),
        });
        let sample = ctx
            .device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("release sampled viewer image"),
                layout: None,
                module: &shader,
                entry_point: Some("release_image"),
                compilation_options: Default::default(),
                cache: None,
            });
        let mailbox = Arc::new(Mailbox {
            reads: AtomicU64::default(),
            latest: Mutex::new(None),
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
            images: Vec::new(),
            value: 0,
            sample,
        })
    }

    pub(crate) fn publish(
        &mut self,
        ctx: &GpuContext,
        source: &wgpu::Texture,
    ) -> Result<u64, String> {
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
        let image = match self.images.iter().find(|i| {
            Arc::strong_count(i) == 1
                && i.texture.size() == source.size()
                && i.texture.format() == output_format
        }) {
            Some(image) => Arc::clone(image),
            None => {
                let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Flutter viewer image"),
                    size: source.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: output_format,
                    usage: wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | if cfg!(test) {
                            wgpu::TextureUsages::COPY_SRC
                        } else {
                            wgpu::TextureUsages::empty()
                        },
                    view_formats: &[],
                });
                #[allow(unsafe_code)]
                let image = unsafe {
                    texture.as_hal::<wgpu::hal::api::Vulkan, _, _>(|t| {
                        t.map(|t| t.raw_handle().as_raw())
                    })
                }
                .ok_or("lost Vulkan viewer image")?;
                let entry = Arc::new(Image {
                    texture,
                    image,
                    format: format.as_raw() as u32,
                });
                self.images.retain(|i| {
                    i.texture.size() == source.size() && i.texture.format() == output_format
                });
                if self.images.len() < 3 {
                    self.images.push(Arc::clone(&entry));
                }
                entry
            }
        };
        let view = image.texture.create_view(&Default::default());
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
        cmd.copy_texture_to_texture(
            source.as_image_copy(),
            image.texture.as_image_copy(),
            source.size(),
        );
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
        ctx.submit([cmd.finish()]);
        self.value = ready;
        let submitted = Arc::clone(&self.timeline);
        ctx.queue.on_submitted_work_done(move || drop(submitted));
        *self
            .mailbox
            .latest
            .lock()
            .map_err(|_| "viewer mailbox unavailable")? = Some(Arc::new(Published {
            image,
            timeline: Arc::clone(&self.timeline),
            ready,
        }));
        Ok(self.token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a Vulkan device with timeline semaphores"]
    fn native_viewer_keeps_old_images_and_signals_completed_copies() {
        let ctx = GpuContext::headless().unwrap();
        let colours = lumit_gpu::ColourEngine::new(&ctx);
        let mut viewer = Viewer::new(&ctx).unwrap();
        let mut held = Vec::new();
        for code in [23u8, 120, 199, 61, 243] {
            let rgba = [code, code, code, 255].repeat(16);
            let srgb = colours.upload_srgb8(&ctx, &rgba, 4, 4);
            let linear = colours.linearise(&ctx, &srgb);
            let prepared = colours.display(&ctx, &linear, lumit_gpu::DisplayParams::NEUTRAL);
            let token = viewer.publish(&ctx, &prepared).unwrap();
            let lease = acquire(token).unwrap();
            assert!(held
                .iter()
                .all(|(prior, _, _): &(DesktopImageLease, _, _)| prior.info.image
                    != lease.info.image));
            held.push((lease, token, prepared));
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
                colours.readback8(&ctx, &publication.image.texture).unwrap(),
                colours.readback8(&ctx, &reference).unwrap()
            );
        }
    }
}
