use wgpu::util::DeviceExt;

use super::{buffer_entry, entry_of, GridSize, UNIFORM_STEP};
use crate::fx::phys_pipes::compile;
use crate::GpuContext;

const POOL_CELLS: u64 = 1024;
const TILE: [u32; 3] = [8, 8, 4];

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct PressGrid {
    cells: [u32; 4],
    low: [f32; 4],
    high: [f32; 4],
}

impl PressGrid {
    fn count(&self) -> u64 {
        self.cells[..3].iter().map(|c| u64::from(*c)).product()
    }

    fn groups(&self, more: u32) -> [u32; 3] {
        [0, 1, 2].map(|i| (self.cells[i] + TILE[i] / 2 * more).div_ceil(TILE[i]))
    }
}

fn grids(size: &GridSize) -> Vec<PressGrid> {
    let fine = size.cells;
    let mut cells = fine;
    let mut wide = 1.0f32;
    let mut out = Vec::new();
    loop {
        let low = wide / (wide * 0.5 + 0.5);
        let high = [0, 1, 2].map(|i| {
            let gap = fine[i] as f32 + 0.5 - (cells[i] as f32 - 0.5) * wide;
            wide / gap.max(wide * 0.25)
        });
        let grid = PressGrid {
            cells: [cells[0], cells[1], cells[2], 0],
            low: [low, low, low, wide],
            high: [high[0], high[1], high[2], 0.0],
        };
        out.push(grid);
        if grid.count() <= POOL_CELLS {
            return out;
        }
        cells = cells.map(|c| c.div_ceil(2));
        wide *= 2.0;
    }
}

pub(super) fn bytes(size: &GridSize) -> u64 {
    let wider = grids(size)
        .iter()
        .skip(1)
        .map(PressGrid::count)
        .sum::<u64>();
    wider * 12
}

#[derive(Debug, Clone, Copy)]
enum Stage {
    Ease,
    Down,
    Settle,
    Up,
    Alone,
}

pub(super) struct PressPass {
    stage: Stage,
    group: wgpu::BindGroup,
    groups: [u32; 3],
}

pub(super) struct PressPipelines {
    one: wgpu::BindGroupLayout,
    two: wgpu::BindGroupLayout,
    ease: wgpu::ComputePipeline,
    down: wgpu::ComputePipeline,
    settle: wgpu::ComputePipeline,
    up: wgpu::ComputePipeline,
    alone: wgpu::ComputePipeline,
}

impl PressPipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        step_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let entries = [
            entry_of(0, wgpu::BufferBindingType::Uniform),
            entry_of(1, wgpu::BufferBindingType::Uniform),
            buffer_entry(2, true),
            buffer_entry(3, true),
            buffer_entry(4, false),
            buffer_entry(5, false),
        ];
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let one = layout("fx-phys-grid-press-one", &entries[..5]);
        let two = layout("fx-phys-grid-press-two", &entries);
        let made = |entry: &'static str, layout: &wgpu::BindGroupLayout| {
            compile(device, module, &[layout, step_layout], entry)
        };
        let ease = made("press_ease", &one);
        let down = made("press_down", &two);
        let settle = made("press_settle", &one);
        let up = made("press_up", &two);
        let alone = made("press_alone", &one);
        Self {
            ease: ease.wait(),
            down: down.wait(),
            settle: settle.wait(),
            up: up.wait(),
            alone: alone.wait(),
            one,
            two,
        }
    }

    pub(super) fn cycles(
        &self,
        ctx: &GpuContext,
        size: &GridSize,
        pressure: &wgpu::Buffer,
        divergence: &wgpu::Buffer,
        spare: [&wgpu::Buffer; 2],
    ) -> [Vec<PressPass>; 2] {
        let grids = grids(size);
        let last = grids.len() - 1;
        let mut bytes = vec![0u8; grids.len() * UNIFORM_STEP as usize];
        for (slot, grid) in bytes.chunks_exact_mut(UNIFORM_STEP as usize).zip(&grids) {
            if let Some(to) = slot.get_mut(..std::mem::size_of::<PressGrid>()) {
                to.copy_from_slice(bytemuck::bytes_of(grid));
            }
        }
        let uniforms = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fx-phys-grid-press"),
                contents: &bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let wider: Vec<[wgpu::Buffer; 3]> = grids
            .iter()
            .skip(1)
            .map(|grid| {
                ["fx-phys-press-first", "fx-phys-press-due", "fx-phys-press"].map(|label| {
                    ctx.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: grid.count() * 4,
                        usage: wgpu::BufferUsages::STORAGE,
                        mapped_at_creation: false,
                    })
                })
            })
            .collect();
        let grid_at = |level: usize| {
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &uniforms,
                offset: level as u64 * UNIFORM_STEP,
                size: wgpu::BufferSize::new(std::mem::size_of::<PressGrid>() as u64),
            })
        };
        let pass = |stage: Stage,
                    [fine, wide]: [usize; 2],
                    buffers: &[&wgpu::Buffer],
                    groups: [u32; 3]| {
            let entries: Vec<wgpu::BindGroupEntry<'_>> = [grid_at(fine), grid_at(wide)]
                .into_iter()
                .chain(buffers.iter().map(|b| b.as_entire_binding()))
                .zip(0u32..)
                .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            let layout = match stage {
                Stage::Down | Stage::Up => &self.two,
                Stage::Ease | Stage::Settle | Stage::Alone => &self.one,
            };
            PressPass {
                stage,
                group: ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("fx-phys-grid-press"),
                    layout,
                    entries: &entries,
                }),
                groups,
            }
        };
        spare.map(|spare| {
            if last == 0 {
                let buffers = [divergence, divergence, pressure];
                return vec![pass(Stage::Alone, [0, 0], &buffers, [1; 3])];
            }
            let levels: Vec<[&wgpu::Buffer; 3]> = std::iter::once([spare, divergence, pressure])
                .chain(wider.iter().map(|b| b.each_ref()))
                .collect();
            let mut out = vec![pass(
                Stage::Ease,
                [0, 0],
                &[pressure, divergence, spare],
                grids[0].groups(0),
            )];
            for l in 0..last {
                let ([first, due, _], [next, next_due, settled]) = (levels[l], levels[l + 1]);
                if l + 1 < last {
                    let buffers = [first, due, next, next_due];
                    let groups = grids[l + 1].groups(0);
                    out.push(pass(Stage::Down, [l, l + 1], &buffers, groups));
                } else {
                    let buffers = [first, due, settled];
                    out.push(pass(Stage::Settle, [l, l + 1], &buffers, [1; 3]));
                }
            }
            for l in (0..last).rev() {
                let ([first, due, now], [.., coarse]) = (levels[l], levels[l + 1]);
                let buffers = [coarse, due, now, first];
                out.push(pass(Stage::Up, [l, l + 1], &buffers, grids[l].groups(1)));
            }
            out
        })
    }

    pub(super) fn cycle(&self, pass: &mut wgpu::ComputePass<'_>, passes: &[PressPass]) {
        for p in passes {
            pass.set_pipeline(match p.stage {
                Stage::Ease => &self.ease,
                Stage::Down => &self.down,
                Stage::Settle => &self.settle,
                Stage::Up => &self.up,
                Stage::Alone => &self.alone,
            });
            pass.set_bind_group(0, &p.group, &[]);
            pass.dispatch_workgroups(p.groups[0], p.groups[1], p.groups[2]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wider_grid_covers_the_last_and_the_widest_fits_one_group() {
        for cells in [[4, 4, 4], [21, 32, 21], [128, 73, 55], [320, 5, 320]] {
            let size = GridSize { cells, h: 0.1 };
            let made = grids(&size);
            for pair in made.windows(2) {
                for i in 0..3 {
                    assert_eq!(pair[1].cells[i], pair[0].cells[i].div_ceil(2));
                }
                assert!(pair[0].count() > POOL_CELLS);
            }
            assert!(made.last().is_some_and(|g| g.count() <= POOL_CELLS));
            assert_eq!(made[0].low, [1.0; 4]);
            assert_eq!(made[0].high, [1.0, 1.0, 1.0, 0.0]);
            let wider: u64 = made[1..].iter().map(PressGrid::count).sum();
            assert_eq!(bytes(&size), wider * 12);
        }
    }
}
