#![allow(clippy::unwrap_used)]

use lumit_gpu::GpuContext;

const SIDE: u32 = 64;
const PASSES: usize = 64;
const ROUNDS: usize = 150;

fn wrong_fills(ctx: &GpuContext, level: u8) -> usize {
    let size = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let pictures: Vec<_> = (0..PASSES)
        .map(|_| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        })
        .collect();
    let bytes = u64::from(SIDE * SIDE * 4);
    let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes * PASSES as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let fill = |encoder: &mut wgpu::CommandEncoder, picture: &wgpu::Texture, n: usize| {
        let to = |v: u8| f64::from(v) / 255.0;
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &picture.create_view(&Default::default()),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: to(level),
                        g: to(n as u8),
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    };
    let mut wrong = 0;
    for _ in 0..ROUNDS {
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        for (n, picture) in pictures.iter().enumerate() {
            fill(&mut encoder, picture, n);
        }
        for (n, picture) in pictures.iter().enumerate() {
            encoder.copy_texture_to_buffer(
                picture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &out,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: bytes * n as u64,
                        bytes_per_row: Some(SIDE * 4),
                        rows_per_image: None,
                    },
                },
                size,
            );
        }
        ctx.submit([encoder.finish()]);
        out.slice(..)
            .map_async(wgpu::MapMode::Read, |done| done.unwrap());
        ctx.device.poll(wgpu::Maintain::Wait);
        let read = out.slice(..).get_mapped_range();
        wrong += read
            .chunks_exact(bytes as usize)
            .enumerate()
            .filter(|(n, picture)| {
                picture
                    .chunks_exact(4)
                    .any(|pixel| pixel != [level, *n as u8, 0, 255])
            })
            .count();
        drop(read);
        out.unmap();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        for picture in &pictures {
            fill(&mut encoder, picture, 255);
        }
        ctx.submit([encoder.finish()]);
    }
    wrong
}

#[test]
fn two_renderers_at_once_each_draw_their_own_pictures() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    let other = ctx.clone_handle();
    let beside = std::thread::spawn(move || wrong_fills(&other, 200));
    let wrong = [wrong_fills(&ctx, 100), beside.join().unwrap()];
    assert_eq!(wrong, [0, 0], "pictures of {}", PASSES * ROUNDS);
}
