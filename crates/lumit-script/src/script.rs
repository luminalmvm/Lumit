//! Running a JavaScript script against the open project.
//!
//! # In plain terms
//!
//! A script sees one object, `lumit`. `lumit.command("layer.add", { comp:
//! "Main", kind: "camera" })` runs any command, and every command is also a
//! method of its own: `lumit.layer.add({ ... })`. Besides those a script can
//! ask the person for a file (`lumit.chooseFile`), read a file in its own
//! folder or one it was given or that was chosen (`lumit.readText`,
//! `lumit.readJson`), and turn another program's seconds into a frame of a
//! comp (`lumit.frameAt`). `print` and `console.log` go to the run's log.
//! After Effects' `File` can also write text files in the script's own folder.
//!
//! The engine is QuickJS with none of its own file, network or process
//! modules, so a script reaches the project and the files above and nothing
//! else. The whole run is one undo step, taken back if the script fails or is
//! stopped.
//!
//! The [`Host`] stays on the caller's thread and the script runs on a thread
//! of its own, so Stop can end a script that loops for ever. Each `lumit` call
//! is handed back to the caller's thread to run. In a browser the script runs
//! in the page's own JavaScript instead, on the page's one thread (`page`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};

use lumit_core::anim::SideInterp;
use lumit_core::time::{CompTime, FrameRate, Rational};
#[cfg(not(target_arch = "wasm32"))]
use rquickjs::context::EvalOptions;
#[cfg(not(target_arch = "wasm32"))]
use rquickjs::convert::Coerced;
#[cfg(not(target_arch = "wasm32"))]
use rquickjs::function::Opt;
#[cfg(not(target_arch = "wasm32"))]
use rquickjs::{CatchResultExt, CaughtError, Context, Ctx, Exception, FromJs, Function, Object};
#[cfg(not(target_arch = "wasm32"))]
use rquickjs::{Runtime, Value as JsValue};
use serde_json::{json, Value};

use crate::include;
use crate::reach::{self, Reach};
use crate::{commands, commands::COMMANDS, one_step, Host, ScriptError};

#[cfg(target_arch = "wasm32")]
mod page;

const LUMIT_JS: &str = include_str!("lumit.js");
const AE_JS: &str = include_str!("ae.js");
const SCRIPTUI_JS: &str = include_str!("scriptui.js");

/// The most memory a script's values may take. Stop is what ends a script
/// that runs away; this keeps one nobody is watching, on the command line,
/// from eating the machine.
const MAX_MEMORY: usize = 1 << 30;
const MAX_READ_BYTES: u64 = 64 << 20;
const MAX_WRITE_BYTES: u64 = 64 << 20;
const MAX_LISTED: usize = 100_000;
/// Lines of `print` kept. A loop printing for ever stops being heard here.
const MAX_LOG_LINES: usize = 10_000;
/// The longest line printed or alert shown, and the most the whole log
/// holds, so a script cannot fill the interface or a reply with text.
const MAX_LINE_BYTES: usize = 4 << 10;
const MAX_LOG_BYTES: usize = 1 << 20;
const MAX_DIALOG_BYTES: usize = 1 << 20;
/// The script thread's stack, and how much of it the engine may use, which
/// leaves room for the runner's own frames under a deeply recursive script.
const STACK_BYTES: usize = 16 << 20;
const ENGINE_STACK_BYTES: usize = 8 << 20;

pub struct RunOptions<'a> {
    pub name: String,
    /// Set it and the script stops at its next step, as if it had failed.
    pub stop: Arc<AtomicBool>,
    pub readable: Vec<PathBuf>,
    pub args: BTreeMap<String, String>,
    /// Ask the person for a file: a title and the extensions it may have.
    /// `None` when they cancel, or when there is nobody to ask.
    pub choose_file: &'a dyn Fn(&str, &[String]) -> Option<PathBuf>,
    /// The script's own file, when it was read from one. The script may read
    /// and list anything in that file's folder.
    pub path: Option<PathBuf>,
    /// Show the person a message, as After Effects' `alert` does. With none
    /// the message goes to the log.
    pub alert: Option<&'a dyn Fn(&str)>,
    /// Show the person a ScriptUI window, described as JSON, or show it again
    /// as it now is, and answer what they did next as JSON, or `None` when
    /// they closed it. Handed `None`, take it down. With none, as on the
    /// command line, a window is cancelled as soon as it is shown.
    pub dialog: Option<&'a Dialog<'a>>,
    pub limits: Limits,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Limits {
    /// Saves and exports into the project's folder or the script's, and
    /// footage from the files the script may read, as File > Run script.
    #[default]
    Script,
    Project,
    /// Wherever the script says, as on the command line, whose caller is
    /// the person.
    Off,
}

pub type Dialog<'a> = dyn Fn(Option<&str>) -> Option<String> + 'a;

fn nobody_to_ask(_: &str, _: &[String]) -> Option<PathBuf> {
    None
}

impl Default for RunOptions<'_> {
    fn default() -> Self {
        Self {
            name: "Script".into(),
            stop: Arc::default(),
            readable: Vec::new(),
            args: BTreeMap::new(),
            choose_file: &nobody_to_ask,
            path: None,
            alert: None,
            dialog: None,
            limits: Limits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    pub log: Vec<String>,
    pub result: Result<Value, RunError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub error: ScriptError,
    /// Counted from 1.
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "Line {line}: {}", self.error),
            None => write!(f, "{}", self.error),
        }
    }
}

impl std::error::Error for RunError {}

type Place = Option<(usize, usize)>;

pub fn run(host: &dyn Host, source: &str, options: RunOptions<'_>) -> RunReport {
    run_with_log(host, source, options, None)
}

pub fn run_with_log(
    host: &dyn Host,
    source: &str,
    options: RunOptions<'_>,
    print: Option<fn(&str)>,
) -> RunReport {
    let log = Arc::new(Mutex::new(Log {
        print,
        ..Log::default()
    }));
    let desk = Desk {
        host,
        choose_file: options.choose_file,
        alert: options.alert,
        dialog: options.dialog,
        log: log.clone(),
        reach: RefCell::new(Reach {
            folder: options.path.as_deref().and_then(reach::script_folder),
            files: options
                .readable
                .iter()
                .filter_map(|p| p.canonicalize().ok())
                .collect(),
            project: options.limits == Limits::Project,
        }),
        limited: options.limits != Limits::Off,
        edited: Cell::new(false),
        written: Cell::new(0),
        step: RefCell::new(None),
    };
    let name = if options.name.is_empty() {
        "Script".to_owned()
    } else {
        options.name.clone()
    };
    let setup = Setup {
        name,
        args: options.args,
        path: options
            .path
            .as_deref()
            .and_then(|p| std::path::absolute(p).ok()),
    };
    let source = match include::expand(
        source,
        setup.path.as_deref(),
        desk.reach.borrow().folder.as_deref(),
        options.limits == Limits::Off,
    ) {
        Ok(source) => source,
        Err((error, line)) => {
            return RunReport {
                log: Vec::new(),
                result: Err(RunError {
                    error,
                    line: Some(line),
                    column: None,
                }),
            }
        }
    };
    let stop = options.stop;
    let mut at = None;
    let result = one_step(host.store(), || {
        let out = evaluate_on(&desk, &setup, source.text.as_str(), &stop, &log).map_err(
            |(error, place)| {
                at = place;
                error
            },
        );
        // Stopped means nothing kept, even when the script got to its end
        // before it noticed.
        if stop.load(Ordering::Relaxed) {
            return Err(ScriptError::Stopped);
        }
        // The run goes onto the History list as one step, which reads
        // better named after the script than after its first edit, or
        // after what the script called its undo group.
        if out.is_ok() && desk.edited.get() {
            let step = desk.step.borrow_mut().take();
            host.store()
                .name_undo_group(step.unwrap_or_else(|| setup.name.clone()));
        }
        out
    });
    let log = log.lock().map(|l| l.lines.clone()).unwrap_or_default();
    RunReport {
        log,
        result: result.map_err(|error| match at {
            Some((line, column)) => {
                let (error, own, included) = source.locate(error, line);
                RunError {
                    error,
                    line: Some(own),
                    // A column on the include line would mean nothing.
                    column: (!included).then_some(column),
                }
            }
            None => RunError {
                error,
                line: None,
                column: None,
            },
        }),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn evaluate_on(
    desk: &Desk<'_>,
    setup: &Setup,
    text: &str,
    stop: &Arc<AtomicBool>,
    log: &Arc<Mutex<Log>>,
) -> Result<Value, (ScriptError, Place)> {
    std::thread::scope(|s| {
        let (ask, asked) = mpsc::sync_channel(0);
        let lumit = Lumit { ask };
        let worker = std::thread::Builder::new()
            .name("script".into())
            .stack_size(STACK_BYTES)
            .spawn_scoped(s, move || evaluate(text, setup, lumit, stop, log))
            .map_err(|e| {
                let error = ScriptError::Failed(format!("The script could not start: {e}."));
                (error, None)
            })?;
        desk.serve(asked);
        match worker.join() {
            Ok(out) => out,
            Err(_) => Err((
                ScriptError::Failed("The script stopped unexpectedly.".into()),
                None,
            )),
        }
    })
}

#[cfg(target_arch = "wasm32")]
fn evaluate_on(
    desk: &Desk<'_>,
    setup: &Setup,
    text: &str,
    _stop: &Arc<AtomicBool>,
    _log: &Arc<Mutex<Log>>,
) -> Result<Value, (ScriptError, Place)> {
    page::evaluate(desk, setup, text)
}

struct Setup {
    name: String,
    args: BTreeMap<String, String>,
    path: Option<PathBuf>,
}

type Job = Box<dyn FnOnce(&Desk<'_>) -> Result<Value, ScriptError> + Send>;

struct Desk<'a> {
    host: &'a dyn Host,
    choose_file: &'a dyn Fn(&str, &[String]) -> Option<PathBuf>,
    alert: Option<&'a dyn Fn(&str)>,
    dialog: Option<&'a Dialog<'a>>,
    log: Arc<Mutex<Log>>,
    reach: RefCell<Reach>,
    limited: bool,
    edited: Cell<bool>,
    written: Cell<u64>,
    step: RefCell<Option<String>>,
}

impl Desk<'_> {
    fn serve(&self, asked: Receiver<(Job, SyncSender<Result<Value, ScriptError>>)>) {
        for (job, answer) in asked {
            // A script that has gone is not waiting for the answer.
            let _ = answer.send(job(self));
        }
    }

    /// Asked before the file system is, so a path out of reach is refused
    /// the same whether it is there or not.
    fn may_read(&self, path: &Path) -> Result<(), ScriptError> {
        if self.reach.borrow().reads(reach::plain(path)?) {
            return Ok(());
        }
        Err(ScriptError::BadArgs(format!(
            "A script can only read files in its own folder or ones you chose or passed to it, and {} is not one.",
            path.display()
        )))
    }

    fn read(&self, path: &Path) -> Result<String, ScriptError> {
        self.may_read(path)?;
        let full = path.canonicalize().map_err(|_| {
            ScriptError::NotFound(format!("{} could not be found.", path.display()))
        })?;
        lumit_ingress::read_capped(&full, MAX_READ_BYTES)
            .map(|bytes| lumit_core::text_file::text_of(&bytes))
            .map_err(|e| ScriptError::Failed(e.to_string()))
    }

    /// Whether `path` is there and whether it is a folder. Anywhere the script
    /// may not look, it is not there, so a script can ask before it reads.
    fn look(&self, path: &Path) -> Value {
        let full = match self.may_read(path) {
            Ok(()) => path.canonicalize().ok(),
            Err(_) => None,
        };
        match full {
            Some(full) => json!({ "exists": true, "folder": full.is_dir() }),
            None => json!({ "exists": false, "folder": false }),
        }
    }

    /// Where the script may write `path`: in its own folder, and never over
    /// the project. Asked before the file system is, as for reading.
    fn may_write(&self, path: &Path) -> Result<PathBuf, ScriptError> {
        let reach = self.reach.borrow();
        if reach.folder.is_none() {
            return Err(ScriptError::BadArgs(
                "This script has no folder of its own, so it cannot write files.".into(),
            ));
        }
        let full = reach.writable(reach::plain(path)?).ok_or_else(|| {
            ScriptError::BadArgs(format!(
                "A script can only write files in its own folder, and {} is not in it.",
                path.display()
            ))
        })?;
        let project = self.host.path().and_then(|p| p.canonicalize().ok());
        if project.is_some() && full.canonicalize().ok() == project {
            return Err(ScriptError::BadArgs(
                "A script cannot write over the project.".into(),
            ));
        }
        Ok(full)
    }

    fn write(&self, path: &Path, text: &str, append: bool) -> Result<Value, ScriptError> {
        let full = self.may_write(path)?;
        let total = self.written.get() + text.len() as u64;
        if total > MAX_WRITE_BYTES {
            return Err(ScriptError::Failed(format!(
                "A script writes at most {} MB of files.",
                MAX_WRITE_BYTES >> 20
            )));
        }
        let failed = |e: std::io::Error| {
            ScriptError::Failed(format!("{} could not be written: {e}.", path.display()))
        };
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&full)
            .map_err(failed)?;
        file.write_all(text.as_bytes()).map_err(failed)?;
        self.written.set(total);
        Ok(Value::Null)
    }

    fn make_folder(&self, path: &Path) -> Result<Value, ScriptError> {
        let full = self.may_write(path)?;
        std::fs::create_dir_all(&full).map_err(|e| {
            ScriptError::Failed(format!("{} could not be made: {e}.", path.display()))
        })?;
        Ok(Value::Null)
    }

    /// Show the script's window as `tree` describes it and answer what the
    /// person did, or take it down when `tree` is empty. Null is closed.
    fn dialog(&self, tree: &str) -> Result<Value, ScriptError> {
        let Some(dialog) = self.dialog else {
            if !tree.is_empty() {
                keep(
                    &self.log,
                    "No window can be shown here, so the dialog was cancelled.".into(),
                );
            }
            return Ok(Value::Null);
        };
        if tree.is_empty() {
            dialog(None);
            return Ok(Value::Null);
        }
        if tree.len() > MAX_DIALOG_BYTES {
            return Err(ScriptError::Failed(
                "That window is too big to show.".into(),
            ));
        }
        Ok(dialog(Some(tree))
            .and_then(|heard| serde_json::from_str(&heard).ok())
            .unwrap_or(Value::Null))
    }

    /// Delete file `path`. A folder is left alone.
    fn remove(&self, path: &Path) -> Result<Value, ScriptError> {
        let full = self.may_write(path)?;
        if !full.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(ScriptError::NotFound(format!(
                "{} is not a file.",
                path.display()
            )));
        }
        std::fs::remove_file(&full).map_err(|e| {
            ScriptError::Failed(format!("{} could not be deleted: {e}.", path.display()))
        })?;
        Ok(Value::Null)
    }

    /// The names in folder `path`, folders marked, in name order.
    fn list(&self, path: &Path) -> Result<Value, ScriptError> {
        self.may_read(path)?;
        let full = path.canonicalize().map_err(|_| {
            ScriptError::NotFound(format!("{} could not be found.", path.display()))
        })?;
        let entries = std::fs::read_dir(&full).map_err(|e| {
            ScriptError::Failed(format!("{} could not be read: {e}.", path.display()))
        })?;
        let mut found: Vec<(String, bool)> = entries
            .filter_map(Result::ok)
            .take(MAX_LISTED)
            .map(|e| {
                let folder = e.file_type().is_ok_and(|t| t.is_dir());
                (e.file_name().to_string_lossy().into_owned(), folder)
            })
            .collect();
        found.sort();
        Ok(found
            .into_iter()
            .map(|(name, folder)| json!({ "name": name, "folder": folder }))
            .collect())
    }

    fn call(&self, name: String, args: Value) -> Result<Value, ScriptError> {
        // The run is already one step, so undo here would take back
        // something from before it.
        if matches!(name.as_str(), "undo" | "redo") {
            return Err(ScriptError::BadArgs(
                "A script cannot undo or redo. Its whole run is one step.".into(),
            ));
        }
        let store = self.host.store();
        let before = store.revision();
        let reach = self.reach.borrow();
        let reach = self.limited.then_some(&*reach);
        let out = commands::run(self.host, reach, &name, args);
        if store.revision() != before {
            self.edited.set(true);
        }
        out
    }

    fn native(&self, kind: &str, a: String, b: String) -> Result<Value, ScriptError> {
        match kind {
            "call" => {
                let args =
                    serde_json::from_str(&b).map_err(|e| ScriptError::BadArgs(e.to_string()))?;
                self.call(a, args)
            }
            "read" => {
                let args =
                    serde_json::from_str(&b).map_err(|e| ScriptError::BadArgs(e.to_string()))?;
                commands::read::run(self.host, &a, args)
            }
            "chooseFile" => {
                let extensions: Vec<String> = serde_json::from_str(&b).unwrap_or_default();
                let Some(path) = (self.choose_file)(&a, &extensions) else {
                    return Ok(Value::Null);
                };
                if let Ok(full) = path.canonicalize() {
                    self.reach.borrow_mut().files.push(full);
                }
                Ok(json!(path.to_string_lossy()))
            }
            "readText" => self.read(Path::new(&a)).map(Value::String),
            "exists" => Ok(self.look(Path::new(&a))),
            "list" => self.list(Path::new(&a)),
            "mayWrite" => self.may_write(Path::new(&a)).map(|_| Value::Null),
            "writeText" => self.write(Path::new(&a), &b, false),
            "appendText" => self.write(Path::new(&a), &b, true),
            "makeFolder" => self.make_folder(Path::new(&a)),
            "removeFile" => self.remove(Path::new(&a)),
            "alert" => {
                match self.alert {
                    Some(alert) => alert(&cut(a)),
                    None => keep(&self.log, a),
                }
                Ok(Value::Null)
            }
            "dialog" => self.dialog(&a),
            "nameStep" => {
                let name = cut(a.trim().to_owned());
                let mut step = self.step.borrow_mut();
                if step.is_none() && !name.is_empty() {
                    *step = Some(name);
                }
                Ok(Value::Null)
            }
            "newKey" => Ok(json!(match self.host.new_key_side() {
                SideInterp::Hold => "hold",
                SideInterp::Bezier { .. } => "bezier",
                _ => "linear",
            })),
            _ => Err(ScriptError::UnknownCommand(kind.to_owned())),
        }
    }
}

const ASKED: [&str; 15] = [
    "call",
    "read",
    "chooseFile",
    "readText",
    "exists",
    "list",
    "mayWrite",
    "writeText",
    "appendText",
    "makeFolder",
    "removeFile",
    "alert",
    "dialog",
    "nameStep",
    "newKey",
];

#[derive(Clone)]
struct Lumit {
    ask: SyncSender<(Job, SyncSender<Result<Value, ScriptError>>)>,
}

impl Lumit {
    fn ask(
        &self,
        job: impl FnOnce(&Desk<'_>) -> Result<Value, ScriptError> + Send + 'static,
    ) -> Result<Value, ScriptError> {
        let (answer, answered) = mpsc::sync_channel(1);
        let gone = || ScriptError::Failed("Lumit is no longer listening.".into());
        self.ask.send((Box::new(job), answer)).map_err(|_| gone())?;
        answered.recv().map_err(|_| gone())?
    }
}

#[derive(Default)]
struct Log {
    print: Option<fn(&str)>,
    lines: Vec<String>,
    bytes: usize,
}

fn keep(log: &Mutex<Log>, line: String) {
    let line = cut(line);
    if let Ok(mut log) = log.lock() {
        if log.lines.len() < MAX_LOG_LINES && log.bytes + line.len() <= MAX_LOG_BYTES {
            log.bytes += line.len();
            let print = log.print;
            let copy = print.map(|f| (f, line.clone()));
            log.lines.push(line);
            drop(log);
            if let Some((write, text)) = copy {
                write(&text);
            }
        }
    }
}

fn cut(text: String) -> String {
    let mut end = MAX_LINE_BYTES;
    if text.len() <= end {
        return text;
    }
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text.get(..end).unwrap_or_default())
}

#[cfg(not(target_arch = "wasm32"))]
fn evaluate(
    source: &str,
    setup: &Setup,
    lumit: Lumit,
    stop: &Arc<AtomicBool>,
    log: &Arc<Mutex<Log>>,
) -> Result<Value, (ScriptError, Place)> {
    let broken = |e: rquickjs::Error| {
        (
            ScriptError::Failed(format!("The script could not start: {e}.")),
            None,
        )
    };
    let runtime = Runtime::new().map_err(broken)?;
    runtime.set_memory_limit(MAX_MEMORY);
    runtime.set_max_stack_size(ENGINE_STACK_BYTES);
    let stop = stop.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || stop.load(Ordering::Relaxed))));
    let context = Context::full(&runtime).map_err(broken)?;
    context.with(|ctx| {
        // The command error a native call last threw, so a script that lets
        // it fly comes back with the error it was rather than its text.
        let thrown = Rc::new(RefCell::new(None));
        let natives = natives(&ctx, &lumit, log, &thrown);
        let outcome = natives.and_then(|n| {
            let prelude: Function = ctx.eval_with_options(LUMIT_JS, options("<lumit>"))?;
            let commands = json!(COMMANDS.iter().map(|c| c.name).collect::<Vec<_>>());
            prelude.call::<_, ()>((
                n.clone(),
                ctx.json_parse(commands.to_string())?,
                ctx.json_parse(json!(setup.args).to_string())?,
            ))?;
            let prelude: Function = ctx.eval_with_options(AE_JS, options("<after-effects>"))?;
            let path = setup
                .path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
            prelude.call::<_, ()>((n.clone(), path, cfg!(windows)))?;
            let prelude: Function = ctx.eval_with_options(SCRIPTUI_JS, options("<scriptui>"))?;
            prelude.call::<_, ()>((n.clone(),))?;
            let value: JsValue = ctx.eval_with_options(source, options(&setup.name))?;
            if let Ok(finish) = n.get::<_, Function>("finish") {
                finish.call::<_, ()>(())?;
            }
            let text = ctx
                .json_stringify(value)
                .ok()
                .flatten()
                .and_then(|s| s.to_string().ok());
            Ok(text
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null))
        });
        let error = thrown.borrow_mut().take();
        outcome
            .catch(&ctx)
            .map_err(|e| failure(&ctx, e, error, &setup.name))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn options(file: &str) -> EvalOptions {
    let mut o = EvalOptions::default();
    // After Effects scripts are written for the old, loose rules.
    o.strict = false;
    o.filename = Some(file.to_owned());
    o
}

#[cfg(not(target_arch = "wasm32"))]
fn natives<'js>(
    ctx: &Ctx<'js>,
    lumit: &Lumit,
    log: &Arc<Mutex<Log>>,
    thrown: &Rc<RefCell<Option<ScriptError>>>,
) -> rquickjs::Result<Object<'js>> {
    let n = Object::new(ctx.clone())?;

    // Every job answers JSON text, and an error is thrown into the script.
    for kind in ASKED {
        let (lumit, thrown) = (lumit.clone(), thrown.clone());
        let asking = Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, a: String, b: Opt<String>| -> rquickjs::Result<String> {
                let b = b.0.unwrap_or_default();
                lumit
                    .ask(move |desk| desk.native(kind, a, b))
                    .map(|v| v.to_string())
                    .map_err(|e| throw(&ctx, &thrown, e))
            },
        )?;
        n.set(kind, asking)?;
    }

    let printed = log.clone();
    n.set(
        "log",
        Function::new(ctx.clone(), move |line: String| keep(&printed, line))?,
    )?;
    let thrown = thrown.clone();
    let rate_thrown = thrown.clone();
    n.set(
        "rateOf",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, fps: f64| -> rquickjs::Result<String> {
                rate_of(fps)
                    .map(|r| r.to_string())
                    .map_err(|e| throw(&ctx, &rate_thrown, e))
            },
        )?,
    )?;
    n.set(
        "frameOn",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, seconds: f64, num: u32, den: u32| -> rquickjs::Result<f64> {
                frame_on(seconds, num, den)
                    .map(|frame| frame as f64)
                    .map_err(|e| throw(&ctx, &thrown, e))
            },
        )?,
    )?;
    Ok(n)
}

fn rate_of(fps: f64) -> Result<Value, ScriptError> {
    FrameRate::from_decimal(fps)
        .map(|r| json!({ "num": r.num(), "den": r.den() }))
        .ok_or_else(|| ScriptError::BadArgs(format!("{fps} is not a frame rate.")))
}

/// The frame nearest another program's time in `seconds`, on a rate of
/// `num / den` frames a second. Nearest rather than the one it falls in,
/// since a sample meant for frame 1 can arrive a hair early (0.0166666 at 60
/// fps).
fn frame_on(seconds: f64, num: u32, den: u32) -> Result<i64, ScriptError> {
    let rate = FrameRate::new(num, den)
        .map_err(|_| ScriptError::BadArgs("That frame rate is nought.".into()))?;
    let t = Rational::from_f64_on_grid(seconds, Rational::FLICK_DEN)
        .map_err(|_| ScriptError::BadArgs("That time is out of range.".into()))?;
    Ok(rate.nearest_frame_at(CompTime(t)))
}

#[cfg(not(target_arch = "wasm32"))]
fn throw(
    ctx: &Ctx<'_>,
    thrown: &RefCell<Option<ScriptError>>,
    error: ScriptError,
) -> rquickjs::Error {
    let message = error.to_string();
    let code = error.code();
    *thrown.borrow_mut() = Some(error);
    match Exception::from_message(ctx.clone(), &message) {
        Ok(e) => {
            let _ = e.as_object().set("code", code);
            e.throw()
        }
        Err(e) => e,
    }
}

/// Why the script failed, and where in it. `thrown` is the last command
/// error, which is what the script failed with if the text matches.
#[cfg(not(target_arch = "wasm32"))]
fn failure<'js>(
    ctx: &Ctx<'js>,
    error: CaughtError<'js>,
    thrown: Option<ScriptError>,
    file: &str,
) -> (ScriptError, Place) {
    match error {
        CaughtError::Exception(e) => {
            let message = e.message().unwrap_or_default();
            let kind: Option<String> = e.get("name").ok();
            let at = e.stack().and_then(|s| place(&s, file));
            let error = match thrown {
                Some(t) if t.to_string() == message => t,
                _ => ScriptError::Failed(match kind.as_deref() {
                    None | Some("" | "Error") => message,
                    Some(kind) => format!("{kind}: {message}"),
                }),
            };
            (error, at)
        }
        CaughtError::Value(v) => {
            let text = Coerced::<String>::from_js(ctx, v).map_or_else(|e| e.to_string(), |s| s.0);
            (ScriptError::Failed(text), None)
        }
        CaughtError::Error(e) => (ScriptError::Failed(e.to_string()), None),
    }
}

/// The first place in `stack` that is in the script itself rather than in
/// Lumit's own JavaScript. A frame reads `at name (file:line:column)`.
fn place(stack: &str, file: &str) -> Place {
    stack.lines().find_map(|frame| {
        let frame = frame.trim();
        let frame = frame
            .strip_prefix("at ")
            .or_else(|| Some(frame.split_once('@')?.1))?;
        let inner = frame
            .rsplit_once('(')
            .map_or(frame, |(_, inner)| inner)
            .trim_end_matches(')');
        let mut parts = inner.rsplitn(3, ':');
        let column = parts.next()?.parse().ok()?;
        let line = parts.next()?.parse().ok()?;
        (parts.next()? == file).then_some((line, column))
    })
}
