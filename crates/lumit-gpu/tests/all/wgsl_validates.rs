//! Every shipped WGSL kernel parses and passes validation.
//!
//! **In plain terms.** The shaders are the little programs that run on the
//! graphics card. Until now the only thing that ever checked them was the card
//! itself, at the moment the pipeline was built — so a typo in a shader
//! compiled fine, shipped fine, and turned up as a black Viewer on a machine
//! with a graphics card, and never at all on a machine or a CI runner without
//! one. This test runs the same front end wgpu runs (`naga`, the shader
//! compiler wgpu is built on) over every `.wgsl` file in the crate and fails on
//! anything it would reject. No graphics card involved, so it runs everywhere
//! and it runs fast.
//!
//! It does NOT check that a shader does the right thing — that is what the
//! CPU-oracle tests in `fx/tests.rs` are for, and those need a card.

use std::path::Path;

/// The shared noise core, exactly as `FxEngine::new` prepends it.
const NOISE_CORE: &str = include_str!("../../src/fx_noise_core.wgsl");
const NOISE_TILES: &str = include_str!("../../src/fx_noise_tiles.wgsl");
/// The shared OCIO sampler, exactly as both its consumers prepend it.
const OCIO_SAMPLE: &str = include_str!("../../src/ocio_sample.wgsl");
/// The layer blend modes' maths, exactly as its consumers prepend it.
const BLEND_CORE: &str = include_str!("../../src/fx_blend_core.wgsl");
/// The lighting kernel, which volumetric light is compiled after.
const LIGHTING: &str = include_str!("../../src/fx_lighting.wgsl");
/// The light maths planes and models share, exactly as both prepend it.
const LIGHT_CORE: &str = include_str!("../../src/light_core.wgsl");
/// What the casters let through, prepended to everything that reads it.
const SHADOW_CORE: &str = include_str!("../../src/shadow_core.wgsl");
const ENVIRONMENT_CORE: &str = include_str!("../../src/environment_core.wgsl");
/// The holographic core, prepended to the holographic kernels.
const HOLO_CORE: &str = include_str!("../../src/fx_holo_core.wgsl");
/// The holographic relief, prepended after the core.
const HOLO_RELIEF: &str = include_str!("../../src/fx_holo_relief.wgsl");
/// Holographic foil's shards, prepended after the relief.
const HOLO_SHATTER: &str = include_str!("../../src/fx_holo_shatter.wgsl");
/// Holographic foil's flakes, and the candidate loop the dots share.
const HOLO_GLITTER: &str = include_str!("../../src/fx_holo_glitter.wgsl");
/// Holographic foil's sparkle dots.
const HOLO_SPARKLE: &str = include_str!("../../src/fx_holo_sparkle.wgsl");
/// Holographic foil's kernel, whose sheet and lights Hologram is compiled after.
const HOLO_FOIL: &str = include_str!("../../src/fx_holographic_foil.wgsl");

#[test]
fn every_wgsl_kernel_parses_and_validates() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut checked = 0usize;
    let mut failures = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "wgsl"))
        .collect();
    // Sorted so a failure list reads the same on every machine.
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string();
        let Ok(source) = std::fs::read_to_string(&path) else {
            failures.push(format!("{name}: unreadable"));
            continue;
        };
        // `fx_noise_core.wgsl` is not a kernel: it is prepended to the kernels
        // that read the noise field, which is WGSL's only way of having a shared
        // module (docs/08 §3.37, §3.38). So it is validated exactly as the engine
        // compiles it — as part of each consumer — rather than on its own, where
        // it has no entry point and its consumers have no `nc_fractal`.
        if name == "fx_noise_core.wgsl"
            || name == "fx_noise_tiles.wgsl"
            || name == "fx_volumetric_boxes.wgsl"
            || name == "ocio_sample.wgsl"
            || name == "fx_blend_core.wgsl"
            || name == "light_core.wgsl"
            || name == "shadow_core.wgsl"
            || name == "environment_core.wgsl"
            || name == "fx_denoise_common.wgsl"
            || name == "fx_holo_core.wgsl"
            || name == "fx_holo_relief.wgsl"
            || name == "fx_holo_shatter.wgsl"
            || name == "fx_holo_glitter.wgsl"
            || name == "fx_holo_sparkle.wgsl"
            || name == "fx_holo_exact.wgsl"
            || name == "fx_holo_tables.wgsl"
            || name == "fx_phys_untraced.wgsl"
            || name == "fx_sim_flock.wgsl"
            || name == "fx_sim_hits.wgsl"
            || name == "fx_phys_behaviours.wgsl"
            || name == "fx_lens_flare_light.wgsl"
            || name == "cloud_core.wgsl"
            || name == "cloud_bindings.wgsl"
            || name == "fx_meshwarp.wgsl"
            || name == "in_between.wgsl"
            || name == "same_read.wgsl"
        {
            continue;
        }
        let gas = |head: &str, tail: &str| {
            format!(
                "{head}
{ENVIRONMENT_CORE}
{}
{}
{tail}",
                include_str!("../../src/cloud_core.wgsl"),
                include_str!("../../src/cloud_bindings.wgsl")
            )
        };
        let source = match name.as_str() {
            "cloud_bake.wgsl" | "cloud_cache_bake.wgsl" | "cloud_shade.wgsl" => {
                gas("", &source).replace("@group(1)", "@group(0)")
            }
            "cloud_front.wgsl" => gas("", &source),
            "composite_gas_soft.wgsl" => {
                format!("{}{source}", include_str!("../../src/composite.wgsl"))
            }
            "model_join_gas_soft.wgsl" => {
                format!("{}{source}", include_str!("../../src/model_join.wgsl"))
            }
            "composite_gas.wgsl" => gas(include_str!("../../src/composite.wgsl"), &source),
            "model_join_gas.wgsl" => gas(include_str!("../../src/model_join.wgsl"), &source),
            "fx_mesh_field.wgsl" | "fx_mesh_sample.wgsl" => {
                format!("{}{source}", include_str!("../../src/fx_meshwarp.wgsl"))
            }
            "fx_timewarp.wgsl" => format!("{}{source}", lumit_gpu::fx::timewarp::IN_BETWEEN),
            "fx_gradient.wgsl" | "fx_turbiniu.wgsl" => {
                format!("{}{source}", include_str!("../../src/fx_colour_mix.wgsl"))
            }
            _ => source,
        };
        let source = if name.starts_with("fx_denoise") {
            format!(
                "{}{source}",
                include_str!("../../src/fx_denoise_common.wgsl")
            )
        } else {
            source
        };
        let source = if name == "fx_particulate_scene.wgsl" || name == "fx_particulate_sim.wgsl" {
            format!("{}{source}", include_str!("../../src/fx_particulate.wgsl"))
        } else {
            source
        };
        let source = if source.contains("NcTiles") {
            format!("{NOISE_TILES}{source}")
        } else {
            source
        };
        // Any `nc_` name means this kernel is one of the core's consumers —
        // Card wipe (docs/08 §3.72) takes only `nc_hash01` and no fractal at
        // all, so the older "does it call nc_fractal" test would have compiled
        // it alone and failed on an unknown identifier.
        let source = if source.contains("nc_") {
            format!("{NOISE_CORE}{source}")
        } else {
            source
        };
        let source = if name == "fx_phys_resolve.wgsl" || name == "fx_phys_flow.wgsl" {
            format!("{}{source}", include_str!("../../src/fx_phys_splat.wgsl"))
        } else {
            source
        };
        let source = if name == "fx_phys_light.wgsl" {
            format!("{source}{}", include_str!("../../src/fx_phys_lit.wgsl"))
        } else if name == "fx_phys_lit.wgsl" {
            format!("{}{source}", include_str!("../../src/fx_phys_light.wgsl"))
        } else {
            source
        };
        let source = if name == "fx_phys_state.wgsl" {
            format!(
                "{}{}{}{source}",
                include_str!("../../src/fx_phys_light.wgsl"),
                include_str!("../../src/fx_phys_lit.wgsl"),
                include_str!("../../src/fx_phys_splat.wgsl")
            )
        } else if name == "fx_phys_flake.wgsl"
            || name == "fx_phys_ribbon.wgsl"
            || name == "fx_phys_points.wgsl"
            || name == "fx_phys_shape.wgsl"
        {
            format!(
                "{}{}{}{}{source}",
                include_str!("../../src/fx_phys_light.wgsl"),
                include_str!("../../src/fx_phys_lit.wgsl"),
                include_str!("../../src/fx_phys_splat.wgsl"),
                include_str!("../../src/fx_phys_state.wgsl")
            )
        } else if name == "fx_phys_floor.wgsl" {
            format!(
                "{}{}{}{}{}{source}",
                include_str!("../../src/fx_phys_light.wgsl"),
                include_str!("../../src/fx_phys_lit.wgsl"),
                include_str!("../../src/fx_phys_splat.wgsl"),
                include_str!("../../src/fx_phys_state.wgsl"),
                include_str!("../../src/fx_phys_surface.wgsl")
            )
        } else if name == "fx_phys_mirror.wgsl" {
            format!(
                "{}{}{}{}{}{}{source}",
                include_str!("../../src/fx_phys_light.wgsl"),
                include_str!("../../src/fx_phys_lit.wgsl"),
                include_str!("../../src/fx_phys_splat.wgsl"),
                include_str!("../../src/fx_phys_state.wgsl"),
                include_str!("../../src/fx_phys_surface.wgsl"),
                include_str!("../../src/fx_phys_floor.wgsl")
            )
        } else {
            source
        };
        let source = if name == "fx_phys_trace.wgsl" {
            lumit_gpu::fx::phys_trace::source(
                &lumit_core::fx::phys::emit_plan::kernel_words(),
                lumit_gpu::fx::phys_pipes::STEP_ALL,
            )
        } else if name == "fx_phys_step.wgsl" {
            format!(
                "{}{}{}",
                include_str!("../../src/fx_phys_common.wgsl"),
                lumit_gpu::fx::phys_pipes::step_source(lumit_gpu::fx::phys_pipes::STEP_ALL),
                include_str!("../../src/fx_phys_untraced.wgsl")
            )
        } else if name == "fx_phys_press.wgsl" {
            format!(
                "{}{}{}{}{source}",
                include_str!("../../src/fx_phys_common.wgsl"),
                include_str!("../../src/fx_phys_air.wgsl"),
                include_str!("../../src/fx_phys_limbs.wgsl"),
                include_str!("../../src/fx_phys_grid.wgsl")
            )
        } else if name.starts_with("fx_phys_") && name != "fx_phys_common.wgsl" {
            format!("{}{source}", include_str!("../../src/fx_phys_common.wgsl"))
        } else {
            source
        };
        let source = if name == "fx_phys_air.wgsl" {
            format!("{source}var<private> phys_forces: PhysForces;\n")
        } else {
            source
        };
        let source = if name == "fx_phys_step.wgsl"
            || name == "fx_phys_grid.wgsl"
            || name == "fx_phys_flow.wgsl"
        {
            format!("{}{source}", include_str!("../../src/fx_phys_air.wgsl"))
        } else {
            source
        };
        let source = if name == "fx_phys_step.wgsl" || name == "fx_phys_grid.wgsl" {
            format!("{}{source}", include_str!("../../src/fx_phys_limbs.wgsl"))
        } else if name == "fx_phys_limbs.wgsl" {
            format!("{source}@group(0) @binding(0) var<storage, read_write> phys_deposit: array<atomic<u32>>;\n")
        } else {
            source
        };
        let source = if name == "fx_phys_emit.wgsl"
            || name == "fx_phys_step.wgsl"
            || name == "fx_phys_flock.wgsl"
        {
            format!(
                "{}{source}",
                lumit_core::fx::phys::emit_plan::kernel_words()
            )
        } else {
            source
        };
        let source = if source.contains("sim_walls(") && !source.contains("fn sim_walls(") {
            format!("{}{source}", include_str!("../../src/fx_sim_hits.wgsl"))
        } else {
            source
        };
        let source = if source.contains("sim_flock_put(") && !source.contains("fn sim_flock_put(")
            || source.contains("sim_steer(") && !source.contains("fn sim_steer(")
        {
            format!("{}{source}", include_str!("../../src/fx_sim_flock.wgsl"))
        } else {
            source
        };
        let source = if name == "fx_volumetric.wgsl" {
            format!(
                "{LIGHTING}{source}{}",
                include_str!("../../src/fx_volumetric_boxes.wgsl")
            )
        } else {
            source
        };
        let source = if name == "fx_lens_flare_combine.wgsl" {
            format!(
                "{}{source}",
                include_str!("../../src/fx_lens_flare_glow.wgsl")
            )
        } else {
            source
        };
        let source = if name == "fx_lens_flare_barrel.wgsl" {
            format!(
                "{}{source}",
                include_str!("../../src/fx_lens_flare_trace.wgsl")
            )
        } else {
            source
        };
        let source = if [
            "fx_lens_flare_detect.wgsl",
            "fx_lens_flare_trace.wgsl",
            "fx_lens_flare_barrel.wgsl",
            "fx_lens_flare_deposit.wgsl",
            "fx_lens_flare_glow.wgsl",
            "fx_lens_flare_combine.wgsl",
        ]
        .contains(&name.as_str())
        {
            format!(
                "{}{source}",
                include_str!("../../src/fx_lens_flare_light.wgsl")
            )
        } else {
            source
        };
        let source = if source.contains("blend_pixel(") {
            format!("{BLEND_CORE}{source}")
        } else {
            source
        };
        let source = if source.contains("LAID") {
            format!("const LAID: bool = true;\n{source}")
        } else {
            source
        };
        let source = if source.contains("transmitted(") {
            format!("{SHADOW_CORE}{source}")
        } else {
            source
        };
        let source = if (source.contains("env_turn(") || source.contains("env_radiance("))
            && !source.contains("struct Environment")
        {
            format!("{ENVIRONMENT_CORE}{source}")
        } else {
            source
        };
        let source = if source.contains("irradiance(") {
            format!("{LIGHT_CORE}{source}")
        } else {
            source
        };
        let source = if name == "fx_hologram.wgsl" {
            format!(
                "{HOLO_FOIL}{}{source}",
                include_str!("../../src/fx_holo_exact.wgsl")
            )
        } else if name == "fx_holographic_foil.wgsl" {
            format!("{source}{}", include_str!("../../src/fx_holo_tables.wgsl"))
        } else {
            source
        };
        let source = if source.contains("holo_sparkle(") {
            format!("{HOLO_SPARKLE}{source}")
        } else {
            source
        };
        let source = if source.contains("holo_glitter(") {
            format!("{HOLO_GLITTER}{source}")
        } else {
            source
        };
        let source = if source.contains("holo_shatter(") {
            format!("{HOLO_SHATTER}{source}")
        } else {
            source
        };
        let source = if source.contains("holo_relief(") {
            format!("{HOLO_RELIEF}{source}")
        } else {
            source
        };
        let source = if source.contains("holo_band(") {
            format!("{HOLO_CORE}{source}")
        } else {
            source
        };
        let source = if source.contains("ocio_apply(") {
            format!("{OCIO_SAMPLE}{source}")
        } else {
            source
        };
        let source = if name == "fx_phys_emit_shape.wgsl" {
            lumit_gpu::fx::phys_pipes::shaped_emit_source(
                &lumit_core::fx::phys::emit_plan::kernel_words(),
            )
        } else {
            source
        };
        let source = if source.contains("SAME_READ") {
            let read = include_str!("../../src/same_read.wgsl");
            format!(
                "const SAME_READ: bool = true;\nconst AMD_LEVELS: bool = false;\n{read}{source}"
            )
        } else {
            source
        };
        let module = match naga::front::wgsl::parse_str(&source) {
            Ok(module) => module,
            Err(e) => {
                failures.push(format!("{name}: parse: {}", e.emit_to_string(&source)));
                continue;
            }
        };
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            // The capabilities wgpu's default device gives a kernel; a shader
            // that needs more than this would fail at pipeline creation on a
            // stock adapter, which is exactly what this catches.
            naga::valid::Capabilities::empty(),
        );
        if let Err(e) = validator.validate(&module) {
            failures.push(format!("{name}: validate: {}", e.emit_to_string(&source)));
            continue;
        }
        let array = |ty| {
            module
                .types
                .get_handle(ty)
                .is_ok_and(|t| matches!(t.inner, naga::TypeInner::Array { .. }))
        };
        let functions = module.functions.iter().map(|(_, f)| f);
        let held = module
            .global_variables
            .iter()
            .any(|(_, g)| g.space == naga::AddressSpace::Private && array(g.ty))
            || functions
                .chain(module.entry_points.iter().map(|e| &e.function))
                .any(|f| f.local_variables.iter().any(|(_, v)| array(v.ty)));
        if held && (name == "fx_phys_step.wgsl" || name == "fx_phys_trace.wgsl") {
            failures.push(format!(
                "{name}: an array in private or function memory, which the card's own compiler refuses in a kernel this size"
            ));
            continue;
        }
        checked += 1;
    }
    assert!(
        failures.is_empty(),
        "invalid WGSL:\n{}",
        failures.join("\n")
    );
    // A guard against the test quietly checking nothing (a moved directory, a
    // filter that stops matching): the crate has dozens of kernels.
    assert!(
        checked >= 20,
        "expected the crate's WGSL kernels to be found, validated {checked}"
    );
}
