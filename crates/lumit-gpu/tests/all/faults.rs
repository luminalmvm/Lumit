#![allow(clippy::unwrap_used)]

use lumit_gpu::GpuContext;

fn refused(ctx: &GpuContext) {
    drop(ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("refused"),
        size: 4,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: true,
    }));
    drop(ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("refused"),
        size: u64::MAX,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    }));
}

fn watched_beside_another(refused_ends_first: bool) {
    let Ok(export) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    let viewer = export.clone_handle();
    std::thread::scope(|threads| {
        let (watching, begun) = std::sync::mpsc::channel();
        let (finish, over) = std::sync::mpsc::channel::<()>();
        export.watch_faults();
        let other = threads.spawn(move || {
            viewer.watch_faults();
            watching.send(()).unwrap();
            over.recv().unwrap();
            viewer.faults()
        });
        begun.recv().unwrap();
        refused(&export);
        let first = refused_ends_first.then(|| export.faults());
        finish.send(()).unwrap();
        assert_eq!(other.join().unwrap(), None, "not the other's error");
        let own = first.unwrap_or_else(|| export.faults());
        assert!(own.is_some(), "its own error");
    });
}

#[test]
fn a_renderer_hears_of_its_own_error_when_it_ends_first() {
    watched_beside_another(true);
}

#[test]
fn a_renderer_hears_of_its_own_error_when_the_other_ends_first() {
    watched_beside_another(false);
}

#[test]
fn an_error_on_a_helper_thread_reaches_the_frame_it_was_for() {
    let Ok(ctx) = GpuContext::headless() else {
        lumit_gpu::no_adapter();
        return;
    };
    ctx.watch_faults();
    let helper = ctx.clone_handle();
    std::thread::spawn(move || refused(&helper)).join().unwrap();
    assert!(ctx.faults().is_some());
    ctx.watch_faults();
    assert_eq!(ctx.faults(), None);
}
