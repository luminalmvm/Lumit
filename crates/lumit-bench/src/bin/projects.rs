use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_render::cache::work_area_frames;
use lumit_render::export::{ExportEvent, ExportSpec};
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use lumit_render::prefetch::Prefetcher;
use lumit_render::profile::FrameProfile;

const RUNS: usize = 3;

struct Options {
    projects: Vec<PathBuf>,
    frames: usize,
    divisor: u32,
    ahead: usize,
    memory: (u64, u64),
    settle: bool,
    hash: bool,
    each: bool,
    layers: bool,
    comp: Option<String>,
    save: Option<PathBuf>,
    export: Option<PathBuf>,
}

const HELP: &str = "\
projects [options] [project ...]
Times drawing Lumit's example projects, or the .lum files named.

  --frames N     frames to draw in each of three runs (16)
  --divisor N    draw at 1/N of the size (1)
  --ahead N      frames to decode ahead (0)
  --card N       memory on the graphics card, in GB (16)
  --memory N     the PC's memory, in GB (64)
  --settle       wait for the graphics card after every frame
  --each         print every frame's time
  --layers       print each layer's time
  --hash         print a hash of every frame
  --save FOLDER  save every frame
  --export FOLDER  export instead of drawing
  --comp NAME    the composition to draw";

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match options().and_then(|o| run(&o)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("projects: {e}");
            ExitCode::FAILURE
        }
    }
}

fn options() -> Result<Options, String> {
    let mut o = Options {
        projects: Vec::new(),
        frames: 16,
        divisor: 1,
        ahead: 0,
        memory: (16, 64),
        settle: false,
        hash: false,
        each: false,
        layers: false,
        comp: None,
        save: None,
        export: None,
    };
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/public/projects");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut number = || {
            args.next()
                .and_then(|v| v.parse::<u32>().ok())
                .ok_or_else(|| format!("{arg} needs a number"))
        };
        match arg.as_str() {
            "--frames" => o.frames = number()?.max(2) as usize,
            "--divisor" => o.divisor = number()?.max(1),
            "--ahead" => o.ahead = number()? as usize,
            "--card" => o.memory.0 = u64::from(number()?),
            "--memory" => o.memory.1 = u64::from(number()?),
            "--settle" => o.settle = true,
            "--each" => o.each = true,
            "--hash" => o.hash = true,
            "--layers" => o.layers = true,
            "--save" => {
                o.hash = true;
                o.save = Some(PathBuf::from(args.next().ok_or("--save needs a folder")?));
            }
            "--export" => {
                o.export = Some(PathBuf::from(args.next().ok_or("--export needs a folder")?));
            }
            "--comp" => o.comp = Some(args.next().ok_or("--comp needs a name")?),
            name if name.starts_with('-') => return Err(format!("no option is called {name}")),
            name if name.ends_with(".lum") => o.projects.push(PathBuf::from(name)),
            name => o.projects.push(folder.join(format!("{name}.lum"))),
        }
    }
    if o.projects.is_empty() {
        for entry in std::fs::read_dir(&folder).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|e| e == "lum") {
                o.projects.push(path);
            }
        }
        o.projects.sort();
    }
    Ok(o)
}

fn run(o: &Options) -> Result<(), String> {
    lumit_budget::set_machine(o.memory.0 << 30, o.memory.1 << 30);
    for effect in lumit_extensions::builtin::effects() {
        lumit_render::gpufx::lfx::register(effect).map_err(|e| e.to_string())?;
    }
    for path in &o.projects {
        let (mut doc, _) = lumit_project::open(path).map_err(|e| e.to_string())?;
        let at = std::path::absolute(path).map_err(|e| e.to_string())?;
        lumit_project::resolve_all_media(&mut doc, at.parent().unwrap_or(&at), &[]);
        let doc = Arc::new(doc);
        let comp = match &o.comp {
            Some(name) => comps(&doc).find(|c| c.name == *name),
            None => outermost(&doc),
        }
        .ok_or("no composition")?;
        match &o.export {
            Some(folder) => export(o, path, folder, &doc, comp)?,
            None => play(o, path, &doc, comp)?,
        }
    }
    Ok(())
}

fn comps(doc: &Document) -> impl Iterator<Item = &Composition> {
    doc.items.iter().filter_map(|item| match item {
        ProjectItem::Composition(c) => Some(&**c),
        _ => None,
    })
}

fn outermost(doc: &Document) -> Option<&Composition> {
    let nested: std::collections::HashSet<_> = comps(doc)
        .flat_map(|c| &c.layers)
        .filter_map(|l| match &l.kind {
            LayerKind::Precomp { comp, .. } => Some(*comp),
            _ => None,
        })
        .collect();
    comps(doc)
        .filter(|c| !nested.contains(&c.id))
        .max_by_key(|c| c.layers.len())
}

fn export(
    o: &Options,
    path: &std::path::Path,
    folder: &std::path::Path,
    doc: &Arc<Document>,
    comp: &Composition,
) -> Result<(), String> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let (start, end) = work_area_frames(comp);
    let last = end.min(start + o.frames);
    let spec = ExportSpec {
        range: Some((start, last)),
        ..ExportSpec::default()
    };
    let file = folder.join(format!("{name}.mp4"));
    let began = Instant::now();
    let running = lumit_render::export::start(Arc::clone(doc), comp.id, Vec::new(), file, spec);
    let (mut first, mut written, mut encoder) = (None, 0, "");
    for event in running.events {
        match event {
            ExportEvent::Encoder(label) => encoder = label,
            ExportEvent::Progress { frame, .. } if frame > 0 => {
                first.get_or_insert(began.elapsed());
                written = frame;
            }
            ExportEvent::Failed(why) => return Err(why),
            _ => {}
        }
    }
    let first = first.ok_or("nothing was exported")?.as_secs_f64() * 1000.0;
    println!(
        "{name:<16} export {written} frames, {encoder}: {:>8.2} ms a frame after a first of {first:.0} ms",
        (ms(began) - first) / (written.max(2) - 1) as f64,
    );
    Ok(())
}

fn play(
    o: &Options,
    path: &std::path::Path,
    doc: &Arc<Document>,
    comp: &Composition,
) -> Result<(), String> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let quality = Quality {
        divisor: o.divisor,
        ..Quality::default()
    };
    let (start, end) = work_area_frames(comp);
    let span = end.saturating_sub(start).max(1);
    let frames = o.frames.min(span);
    let mut r = HeadlessRenderer::new()?;
    let (card, memory) =
        lumit_budget::budgets_for(o.memory.0 << 30, o.memory.1 << 30, r.unified_memory());
    r.set_memory_budgets(card, memory);
    r.set_effect_cache_budget(usize::try_from(card / 16).unwrap_or(usize::MAX));
    r.set_decode_budget(usize::try_from(memory / 8).unwrap_or(usize::MAX));
    r.keep_effect_outputs(false);
    r.file_repeated_effect_outputs(true);
    r.render_prepared(doc, comp.id, start as u64, quality, true, false)?;
    r.settle_gpu();

    let mut costs = Vec::new();
    let (mut walk, mut total) = (0.0, 0.0);
    for run in 0..RUNS {
        let from = start + (span - frames) * run / (RUNS - 1);
        r.render_prepared(doc, comp.id, from as u64, quality, true, false)?;
        r.settle_gpu();
        let mut ahead = Prefetcher::default();
        let last = from + frames - 1;
        let mut asked = from;
        let began = Instant::now();
        for frame in from + 1..=last {
            let t = Instant::now();
            if o.ahead > 0 {
                for done in ahead.drain() {
                    r.preload_decoded(done);
                }
                let reach = (frame + o.ahead).min(last);
                for future in asked.max(frame - 1) + 1..=reach {
                    let wants = r.prefetch_wants(doc, comp.id, future as u64, quality);
                    ahead.request(wants);
                }
                asked = asked.max(reach);
            }
            let made = r.render_prepared(doc, comp.id, frame as u64, quality, true, false)?;
            let walked = ms(t);
            if o.settle || o.hash {
                r.settle_gpu();
            }
            walk += walked;
            costs.push(ms(t));
            if o.each {
                println!("  frame {frame}: {:.1} ms", ms(t));
            }
            if o.hash {
                let (w, h, pixels) = r.read_back_prepared(&made).ok_or("no readback")?;
                println!("{name} {frame} {w}x{h} {:016x}", fnv(&pixels));
                if let Some(folder) = &o.save {
                    let file = folder.join(format!("{name}-{frame}-{w}x{h}.rgba"));
                    std::fs::write(file, &pixels).map_err(|e| e.to_string())?;
                }
            }
        }
        r.settle_gpu();
        total += ms(began);
    }
    if o.hash {
        return Ok(());
    }
    let count = costs.len() as f64;
    costs.sort_by(f64::total_cmp);
    println!(
        "{name:<16} {:>4}x{:<4} {:>8.2} ms {:>7.2} fps  walk {:>7.2}  median {:>8.2}  worst {:>8.2}",
        comp.width,
        comp.height,
        total / count,
        1000.0 * count / total,
        walk / count,
        costs[costs.len() / 2],
        costs[costs.len() - 1],
    );
    if o.layers {
        layers(&mut r, doc, comp, (start + span / 2) as u64, quality)?;
    }
    Ok(())
}

fn layers(
    r: &mut HeadlessRenderer,
    doc: &Arc<Document>,
    comp: &Composition,
    frame: u64,
    quality: Quality,
) -> Result<(), String> {
    let seen: Arc<Mutex<Option<FrameProfile>>> = Arc::default();
    let sink = Arc::clone(&seen);
    r.set_profile_sink(Some(Arc::new(move |p| {
        if let Ok(mut slot) = sink.lock() {
            *slot = Some(p);
        }
    })));
    r.measure_frames(true);
    r.render_prepared(doc, comp.id, frame, quality, true, false)?;
    r.measure_frames(false);
    while r.poll_frame_profile() {
        std::thread::yield_now();
    }
    let Some(p) = seen.lock().ok().and_then(|mut slot| slot.take()) else {
        return Ok(());
    };
    println!(
        "  frame {frame}: {:.1} ms, stages {:.1?}",
        p.total_ms, p.stage_ms
    );
    for timing in &p.layers {
        let Some(layer) = comp.layers.iter().find(|l| l.id == timing.layer) else {
            continue;
        };
        println!("  {:>8.2} ms  {}", timing.ms, layer.name);
        for effect in &timing.effects {
            let kind = layer
                .effects
                .iter()
                .find(|e| e.id == effect.effect)
                .map(|e| format!("{:?}", e.effect));
            println!("    {:>8.2}  {}", effect.ms, kind.unwrap_or_default());
        }
    }
    Ok(())
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}
