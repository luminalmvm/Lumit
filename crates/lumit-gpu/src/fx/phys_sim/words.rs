use crate::GpuContext;

#[derive(Debug, Clone, Copy, Default)]
pub struct SolidWords<'a> {
    pub head: &'a [u32],
    pub far: Option<&'a wgpu::Buffer>,
    pub tail: &'a [u32],
}

impl SolidWords<'_> {
    pub(super) fn laid(&self, ctx: &GpuContext) -> Option<wgpu::Buffer> {
        let far = self.far.map_or(0, wgpu::Buffer::size);
        let [head, tail] = [self.head, self.tail].map(|w| std::mem::size_of_val(w) as u64);
        let size = head + far + tail;
        if size == 0 {
            return None;
        }
        let laid = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fx-phys-solid-words"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        for (at, words) in [(0, self.head), (head + far, self.tail)] {
            if !words.is_empty() {
                ctx.queue
                    .write_buffer(&laid, at, bytemuck::cast_slice(words));
            }
        }
        if let Some(from) = self.far {
            let mut enc = ctx.encoder("fx-phys-solid-words");
            enc.copy_buffer_to_buffer(from, 0, &laid, head, far);
        }
        Some(laid)
    }
}
