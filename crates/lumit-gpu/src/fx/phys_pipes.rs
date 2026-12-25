use crate::pipeline_cache::DevicePipelines as _;
use crate::GpuContext;

pub const LANES: u32 = 64;
pub const SCAN_BLOCK: u32 = 256;
pub const PASS_STRIDE: u64 = 256;
pub const MOST_GROUPS: u32 = 65_535;
pub const STEP_EVENTS: u32 = 1;
pub const STEP_CONVERGE: u32 = 2;
pub const STEP_FLIGHT: u32 = 4;
pub const STEP_FORCES: u32 = 8;
pub const STEP_BEHAVIOURS: u32 = 16;
pub const STEP_ALL: u32 = 31;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PhysPass {
    pub dt: f32,
    pub t0: f32,
    pub h0: f32,
    pub turns: u32,
    pub coarse_len: f32,
    pub coarse_step: f32,
    pub cap: u32,
    pub blocks: u32,
    pub first: u32,
    pub count: u32,
    pub base: u32,
    pub births: u32,
    pub offset: f32,
    pub span: f32,
    pub seed: u32,
    pub pose_dt: f32,
    pub from: [[f32; 4]; 4],
    pub to: [[f32; 4]; 4],
    pub kids: u32,
    pub room: u32,
    pub kid_cap: u32,
    pub hist: u32,
    pub grid: [f32; 4],
    pub cells: [u32; 4],
    pub feel: [f32; 4],
}

pub const MOST_COLLIDERS: usize = 8;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PhysCollider {
    pub o: [f32; 3],
    pub w: f32,
    pub u: [f32; 3],
    pub h: f32,
    pub v: [f32; 3],
    pub flags: u32,
    pub n: [f32; 3],
    pub moving: u32,
    pub d_o: [f32; 3],
    pub mask_at: u32,
    pub d_u: [f32; 3],
    pub mask_w: u32,
    pub d_v: [f32; 3],
    pub mask_h: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PhysColliders {
    pub count: u32,
    pub moving: u32,
    pub ppm: f32,
    pub solids: u32,
    pub list: [PhysCollider; MOST_COLLIDERS],
}

#[must_use]
pub fn groups(n: u32, lanes: u32) -> [u32; 2] {
    let g = n.div_ceil(lanes);
    [g.min(MOST_GROUPS), g.div_ceil(MOST_GROUPS)]
}

pub struct PhysPipes {
    pub(super) emit_layout: wgpu::BindGroupLayout,
    pub(super) step_layout: wgpu::BindGroupLayout,
    pub(super) compact_layout: wgpu::BindGroupLayout,
    pub(super) kid_layout: wgpu::BindGroupLayout,
    pub(super) size_layout: wgpu::BindGroupLayout,
    pub(super) emit: wgpu::ComputePipeline,
    shaped: std::sync::OnceLock<wgpu::ComputePipeline>,
    words: String,
    device: wgpu::Device,
    step_modules: [wgpu::ShaderModule; 2],
    steps: std::sync::Mutex<Vec<(u32, wgpu::ComputePipeline)>>,
    soon: std::sync::Mutex<Vec<(u32, crate::compiling::Compiling<wgpu::ComputePipeline>)>>,
    pub(super) open: wgpu::ComputePipeline,
    pub(super) scan: wgpu::ComputePipeline,
    pub(super) sums: wgpu::ComputePipeline,
    pub(super) place: wgpu::ComputePipeline,
    pub(super) close: wgpu::ComputePipeline,
    pub(super) flock_layout: wgpu::BindGroupLayout,
    pub(super) flock_add: wgpu::ComputePipeline,
    pub(super) kid_open: wgpu::ComputePipeline,
    pub(super) kid_scan: wgpu::ComputePipeline,
    pub(super) kid_sums: wgpu::ComputePipeline,
    pub(super) kid_clear: wgpu::ComputePipeline,
    pub(super) kid_place: wgpu::ComputePipeline,
    pub(super) size_first: wgpu::ComputePipeline,
    pub(super) size_kids: wgpu::ComputePipeline,
    pub(super) trace: std::sync::Mutex<Option<(u32, super::phys_trace::TraceSoon)>>,
    pub(super) spare: super::phys_spare::Spare,
}

pub(super) fn step_constants(parts: u32) -> std::collections::HashMap<String, f64> {
    [
        ("PHYS_EVENTS", STEP_EVENTS),
        ("PHYS_CONVERGE", STEP_CONVERGE),
        ("PHYS_FLIGHT", STEP_FLIGHT),
        ("PHYS_FORCES", STEP_FORCES),
    ]
    .into_iter()
    .map(|(name, bit)| (name.to_owned(), f64::from(u8::from(parts & bit != 0))))
    .collect()
}

#[must_use]
pub fn step_source(parts: u32) -> String {
    let step = include_str!("../fx_phys_step.wgsl");
    if parts & STEP_BEHAVIOURS != 0 {
        return [
            include_str!("../fx_sim_flock.wgsl"),
            include_str!("../fx_sim_hits.wgsl"),
            include_str!("../fx_phys_behaviours.wgsl"),
            step,
        ]
        .concat();
    }
    let mut plain = String::with_capacity(step.len());
    let mut cut: Option<usize> = None;
    for line in step.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        match cut {
            Some(at) if indent == at && line.trim() == "}" => cut = None,
            Some(_) => {}
            None if line.trim() == "if (phys_behaves()) {" => cut = Some(indent),
            None => plain.push_str(line),
        }
    }
    plain
}

#[must_use]
pub fn reshapes(settings: &[u8]) -> bool {
    let word = |i: usize| {
        settings
            .get(i * 4..i * 4 + 4)
            .and_then(|b| b.try_into().ok())
            .map_or(0, u32::from_le_bytes)
    };
    [4, 5, 8, 9].map(word) != [0; 4] || [6, 7].map(word) != [1.0f32.to_bits(); 2]
}

#[must_use]
pub fn shaped_emit_source(words: &str) -> String {
    let emit = include_str!("../fx_phys_emit.wgsl").replacen(
        "    let shaped = pos;
",
        "    if (burst == 0u) {
        phys_reshape(emitter, c, axis, f, &pos, &dir, &dead, &st);
    }
    let shaped = pos;
",
        1,
    );
    [
        words,
        include_str!("../fx_phys_common.wgsl"),
        include_str!("../fx_phys_emit_shape.wgsl"),
        &emit,
    ]
    .concat()
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn uniform(binding: u32, dynamic: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) fn compile(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layouts: &[&wgpu::BindGroupLayout],
    entry: &'static str,
) -> crate::compiling::Compiling<wgpu::ComputePipeline> {
    compile_with(device, module, layouts, entry, Default::default())
}

pub(crate) fn compile_with(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layouts: &[&wgpu::BindGroupLayout],
    entry: &'static str,
    constants: std::collections::HashMap<String, f64>,
) -> crate::compiling::Compiling<wgpu::ComputePipeline> {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(entry),
        bind_group_layouts: layouts,
        push_constant_ranges: &[],
    });
    let (device, module) = (device.clone(), module.clone());
    crate::compiling::Compiling::start(move || {
        device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                zero_initialize_workgroup_memory: false,
            },
            cache: None,
        })
    })
}

impl PhysPipes {
    #[must_use]
    pub fn new(ctx: &GpuContext, words: &str) -> Self {
        Self::with_trace(ctx, words, None, false)
    }

    #[must_use]
    pub fn with_trace(ctx: &GpuContext, words: &str, first: Option<u32>, trace: bool) -> Self {
        let device = &ctx.device;
        let module = |label: &str, words: &str, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(
                    [words, include_str!("../fx_phys_common.wgsl"), source]
                        .concat()
                        .into(),
                ),
            })
        };
        let emit_module = module("fx-phys-emit", words, include_str!("../fx_phys_emit.wgsl"));
        let step_words = [
            words,
            include_str!("../fx_phys_air.wgsl"),
            include_str!("../fx_phys_limbs.wgsl"),
        ]
        .concat();
        let step_modules = [0, STEP_BEHAVIOURS].map(|parts| {
            module(
                "fx-phys-step",
                &step_words,
                &[
                    step_source(parts).as_str(),
                    include_str!("../fx_phys_untraced.wgsl"),
                ]
                .concat(),
            )
        });
        let compact_module = module(
            "fx-phys-compact",
            "",
            include_str!("../fx_phys_compact.wgsl"),
        );
        let kid_module = module("fx-phys-kids", "", include_str!("../fx_phys_kids.wgsl"));
        let size_module = module("fx-phys-sizes", "", include_str!("../fx_phys_sizes.wgsl"));
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let emit_layout = layout(
            "fx-phys-emit",
            &[
                uniform(0, true),
                uniform(1, false),
                uniform(2, false),
                storage(3, false),
                storage(4, true),
            ],
        );
        let step_layout = layout(
            "fx-phys-step",
            &[
                uniform(0, true),
                uniform(1, false),
                uniform(2, false),
                storage(3, true),
                storage(4, false),
                uniform(6, false),
                uniform(7, false),
                uniform(8, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                storage(13, true),
                storage(14, false),
                storage(5, false),
                storage(10, false),
                storage(11, false),
                storage(12, false),
                storage(15, true),
                uniform(16, false),
                storage(17, true),
            ],
        );
        let flock_layout = layout(
            "fx-phys-flock",
            &[uniform(1, false), storage(3, true), storage(15, false)],
        );
        let kid_layout = layout(
            "fx-phys-kids",
            &[
                uniform(0, true),
                storage(3, false),
                storage(4, false),
                storage(5, false),
                storage(10, true),
                storage(11, true),
                storage(12, false),
            ],
        );
        let size_layout = layout(
            "fx-phys-sizes",
            &[
                uniform(0, false),
                storage(1, true),
                storage(2, true),
                storage(3, false),
            ],
        );
        let compact_layout = layout(
            "fx-phys-compact",
            &[
                uniform(0, true),
                storage(3, false),
                storage(4, true),
                storage(5, false),
            ],
        );
        let pipeline =
            |entry: &'static str, module: &wgpu::ShaderModule, layout: &wgpu::BindGroupLayout| {
                compile(device, module, &[layout], entry)
            };
        let trace = first.filter(|_| trace).and_then(|parts| {
            super::phys_trace::TracePipe::start(ctx, &step_layout, words, parts)
                .map(|soon| (parts, soon))
        });
        let soon = first.map_or_else(Vec::new, |parts| {
            vec![(
                parts,
                compile_with(
                    device,
                    &step_modules[usize::from(parts & STEP_BEHAVIOURS != 0)],
                    &[&step_layout],
                    "phys_step",
                    step_constants(parts),
                ),
            )]
        });
        let emit = pipeline("phys_emit", &emit_module, &emit_layout);
        let open = pipeline("phys_open", &compact_module, &compact_layout);
        let scan = pipeline("phys_scan", &compact_module, &compact_layout);
        let sums = pipeline("phys_sums", &compact_module, &compact_layout);
        let place = pipeline("phys_place", &compact_module, &compact_layout);
        let close = pipeline("phys_close", &compact_module, &compact_layout);
        let kid_open = pipeline("phys_kid_open", &kid_module, &kid_layout);
        let kid_scan = pipeline("phys_kid_scan", &kid_module, &kid_layout);
        let kid_sums = pipeline("phys_kid_sums", &kid_module, &kid_layout);
        let kid_clear = pipeline("phys_kid_clear", &kid_module, &kid_layout);
        let kid_place = pipeline("phys_kid_place", &kid_module, &kid_layout);
        let size_first = pipeline("phys_size_first", &size_module, &size_layout);
        let size_kids = pipeline("phys_size_kids", &size_module, &size_layout);
        let flock_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fx-phys-flock"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    words,
                    include_str!("../fx_sim_flock.wgsl"),
                    include_str!("../fx_phys_flock.wgsl"),
                ]
                .concat()
                .into(),
            ),
        });
        let flock_add = pipeline("phys_flock_add", &flock_module, &flock_layout);
        Self {
            emit: emit.wait(),
            shaped: std::sync::OnceLock::new(),
            words: words.to_owned(),
            device: device.clone(),
            step_modules,
            steps: std::sync::Mutex::new(Vec::new()),
            soon: std::sync::Mutex::new(soon),
            open: open.wait(),
            scan: scan.wait(),
            sums: sums.wait(),
            place: place.wait(),
            close: close.wait(),
            flock_add: flock_add.wait(),
            flock_layout,
            kid_open: kid_open.wait(),
            kid_scan: kid_scan.wait(),
            kid_sums: kid_sums.wait(),
            kid_clear: kid_clear.wait(),
            kid_place: kid_place.wait(),
            kid_layout,
            size_first: size_first.wait(),
            size_kids: size_kids.wait(),
            size_layout,
            emit_layout,
            step_layout,
            compact_layout,
            trace: std::sync::Mutex::new(trace),
            spare: super::phys_spare::Spare::new(device),
        }
    }
}

impl PhysPipes {
    pub fn shaped_emit(&self) -> wgpu::ComputePipeline {
        if let Some(made) = self.shaped.get() {
            return made.clone();
        }
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fx-phys-emit-shape"),
                source: wgpu::ShaderSource::Wgsl(shaped_emit_source(&self.words).into()),
            });
        let made = compile(&self.device, &module, &[&self.emit_layout], "phys_emit").wait();
        self.shaped.get_or_init(|| made).clone()
    }

    pub fn step(&self, parts: u32, stop: &dyn Fn() -> bool) -> Option<wgpu::ComputePipeline> {
        let ready = |steps: &Vec<(u32, wgpu::ComputePipeline)>| {
            steps
                .iter()
                .find(|(p, _)| *p == parts)
                .map(|(_, s)| s.clone())
        };
        if let Some(step) = ready(&*self.steps.lock().ok()?) {
            return Some(step);
        }
        let started = self.soon.lock().ok().and_then(|mut soon| {
            let at = soon.iter().position(|(p, _)| *p == parts)?;
            Some(soon.swap_remove(at).1)
        });
        let compiling = started.unwrap_or_else(|| {
            compile_with(
                &self.device,
                &self.step_modules[usize::from(parts & STEP_BEHAVIOURS != 0)],
                &[&self.step_layout],
                "phys_step",
                step_constants(parts),
            )
        });
        match compiling.wait_or(stop) {
            Ok(step) => {
                self.steps.lock().ok()?.push((parts, step.clone()));
                Some(step)
            }
            Err(compiling) => {
                self.soon.lock().ok()?.push((parts, compiling));
                None
            }
        }
    }
}
