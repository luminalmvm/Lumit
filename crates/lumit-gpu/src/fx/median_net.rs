use crate::own_shader::OwnShaders as _;
use crate::pipeline_cache::DevicePipelines as _;
use std::fmt::Write;

use super::warm::Warm;
use crate::GpuContext;

const HEAD: &str = include_str!("../fx_median_net.wgsl");

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct NetParams {
    pub(super) alpha_on: f32,
    pub(super) mix_amt: f32,
    pub(super) _pad: [f32; 2],
}

pub(super) struct MedianNet {
    layout: wgpu::PipelineLayout,
    kernels: [Warm<wgpu::ComputePipeline>; 3],
}

#[cfg(any(
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
pub(super) fn build(ctx: &GpuContext, net: &MedianNet) {
    for radius in 1..=3 {
        net.of(ctx, radius, false);
    }
}

impl MedianNet {
    pub(super) fn new(ctx: &GpuContext, layout: &wgpu::BindGroupLayout) -> Self {
        Self {
            layout: ctx.effect_layout("fx-median-net", &[layout]),
            kernels: Default::default(),
        }
    }

    pub(super) fn of(
        &self,
        ctx: &GpuContext,
        radius: i32,
        behind: bool,
    ) -> Option<&wgpu::ComputePipeline> {
        let radius = usize::try_from(radius).ok()?;
        let held = self.kernels.get(radius.checked_sub(1)?)?;
        let (device, layout, working) = (ctx.device.clone(), self.layout.clone(), ctx.working());
        held.get_or_start(behind, move || {
            let source = kernel(radius);
            let module = device.own_shader(wgpu::ShaderModuleDescriptor {
                label: Some("fx-median-net"),
                source: wgpu::ShaderSource::Wgsl(super::at_depth(working, &source).into()),
            });
            device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("fx-median-net"),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("median_net"),
                compilation_options: Default::default(),
                cache: None,
            })
        })
    }
}

#[derive(Clone, Copy)]
struct Step {
    max: bool,
    a: usize,
    b: usize,
}

struct Net {
    inputs: usize,
    steps: Vec<Step>,
}

impl Net {
    fn add(&mut self, max: bool, a: usize, b: usize) -> usize {
        self.steps.push(Step { max, a, b });
        self.inputs + self.steps.len() - 1
    }

    fn order(&mut self, wires: &mut [Option<usize>], i: usize, j: usize) {
        match (wires[i], wires[j]) {
            (Some(a), Some(b)) => {
                wires[i] = Some(self.add(false, a, b));
                wires[j] = Some(self.add(true, a, b));
            }
            (None, late) => {
                wires[i] = late;
                wires[j] = None;
            }
            (Some(_), None) => {}
        }
    }

    fn sort(&mut self, values: Vec<usize>) -> Vec<usize> {
        let size = values.len().next_power_of_two();
        let mut wires: Vec<Option<usize>> = values.into_iter().map(Some).collect();
        wires.resize(size, None);
        let mut pairs = Vec::new();
        sorting(0, size, &mut pairs);
        for (i, j) in pairs {
            self.order(&mut wires, i, j);
        }
        wires.into_iter().flatten().collect()
    }

    fn merge(&mut self, a: &[usize], b: &[usize]) -> Vec<usize> {
        let half = a.len().max(b.len()).next_power_of_two();
        let mut wires = vec![None; 2 * half];
        for (wire, v) in wires.iter_mut().zip(a) {
            *wire = Some(*v);
        }
        for (wire, v) in wires.iter_mut().skip(half).zip(b) {
            *wire = Some(*v);
        }
        let mut pairs = Vec::new();
        merging(0, 2 * half, 1, &mut pairs);
        for (i, j) in pairs {
            self.order(&mut wires, i, j);
        }
        wires.into_iter().flatten().collect()
    }

    fn ranked(&mut self, a: &[usize], b: &[usize], rank: usize) -> usize {
        let mut best = None;
        for i in rank.saturating_sub(b.len())..=rank.min(a.len()) {
            let from_a = i.checked_sub(1).and_then(|i| a.get(i)).copied();
            let from_b = (rank - i).checked_sub(1).and_then(|j| b.get(j)).copied();
            let top = match (from_a, from_b) {
                (Some(a), Some(b)) => self.add(true, a, b),
                (Some(v), None) | (None, Some(v)) => v,
                (None, None) => continue,
            };
            best = Some(best.map_or(top, |best| self.add(false, best, top)));
        }
        best.unwrap_or(0)
    }
}

fn merging(first: usize, len: usize, stride: usize, out: &mut Vec<(usize, usize)>) {
    let wide = stride * 2;
    if wide < len {
        merging(first, len, wide, out);
        merging(first + stride, len, wide, out);
        let last = first + len - stride;
        out.extend(
            (first + stride..last)
                .step_by(wide)
                .map(|i| (i, i + stride)),
        );
    } else {
        out.push((first, first + stride));
    }
}

fn sorting(first: usize, len: usize, out: &mut Vec<(usize, usize)>) {
    if len > 1 {
        let half = len / 2;
        sorting(first, half, out);
        sorting(first + half, half, out);
        merging(first, len, 1, out);
    }
}

fn kernel(radius: usize) -> String {
    let span = 2 * radius + 2;
    let window = span - 1;
    let rank = (window * window).div_ceil(2);
    let texel = |x: usize, y: usize| y * span + x;
    let mut net = Net {
        inputs: span * span,
        steps: Vec::new(),
    };
    let shared = 1..window;
    let core = shared
        .clone()
        .flat_map(|y| shared.clone().map(move |x| texel(x, y)))
        .collect();
    let core = net.sort(core);
    let skipped = rank.saturating_sub(2 * window);
    let middle = core.get(skipped..rank.min(core.len())).unwrap_or(&[]);
    let sides = [0, window].map(|x| net.sort(shared.clone().map(|y| texel(x, y)).collect()));
    let rows = [0, window].map(|y| net.sort(shared.clone().map(|x| texel(x, y)).collect()));
    let mut answers = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, side) in sides.iter().enumerate() {
            let edges = net.merge(side, row);
            let edges = net.merge(&edges, &[texel(x * window, y * window)]);
            answers.push((x, y, net.ranked(middle, &edges, rank - skipped)));
        }
    }
    let mut live = vec![false; net.inputs + net.steps.len()];
    for (_, _, v) in &answers {
        live[*v] = true;
    }
    for (at, step) in net.steps.iter().enumerate().rev() {
        if live[net.inputs + at] {
            live[step.a] = true;
            live[step.b] = true;
        }
    }
    let mut out = String::from(HEAD.trim_end().trim_end_matches('}'));
    let _ = writeln!(out, "    let xy = vec2<i32>(gid.xy) * 2 - {radius};");
    let mut loaded = vec![false; net.inputs];
    for (at, step) in net.steps.iter().enumerate() {
        if !live[net.inputs + at] {
            continue;
        }
        for v in [step.a, step.b] {
            if v < net.inputs && !std::mem::replace(&mut loaded[v], true) {
                let (x, y) = (v % span, v / span);
                let _ = writeln!(out, "    let v{v} = at(xy + vec2<i32>({x}, {y}), last);");
            }
        }
        let (name, op) = (net.inputs + at, if step.max { "max" } else { "min" });
        let _ = writeln!(out, "    let v{name} = {op}(v{}, v{});", step.a, step.b);
    }
    for (x, y, v) in answers {
        let _ = writeln!(
            out,
            "    put(xy + vec2<i32>({}, {}), last, v{v});",
            x + radius,
            y + radius
        );
    }
    out.push_str("}\n");
    out
}
