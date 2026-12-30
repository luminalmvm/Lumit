#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::model::Document;
use lumit_project::{autosave, beside, fixtures, open, pack, save};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

const PROJECT: &str = "LUMIT_SAVE_UNTIL_KILLED";
const KILLS: &str = "LUMIT_KILLS";

fn made(doc: &Document) -> u64 {
    doc.extra["made"].as_u64().unwrap()
}

#[test]
#[ignore = "the half of the test below that is killed"]
fn save_until_killed() {
    let Some(path) = std::env::var_os(PROJECT).map(PathBuf::from) else {
        return;
    };
    let mut doc = fixtures::stress_document(&fixtures::StressParams {
        comps: 8,
        layers_total: 200,
        biggest_comp_layers: 40,
        keyframes_total: 6_000,
        footage_items: 40,
    });
    let first = open(&path).map_or(0, |(doc, _)| made(&doc));
    let mut said = std::io::stdout();
    for n in first + 1.. {
        doc.extra.insert("made".into(), n.into());
        if n % 3 == 0 {
            pack::save_packed(&doc, &path, Some(&path), &[], &mut |_, _| true).unwrap();
        } else {
            save(&doc, &path).unwrap();
        }
        writeln!(said, "saved {n}").unwrap();
        autosave(&doc, &path, 5).unwrap();
        writeln!(said, "autosaved {n}").unwrap();
        said.flush().unwrap();
    }
}

fn last(said: &str, what: &str) -> u64 {
    let mut numbers = said.lines().filter_map(|line| line.strip_prefix(what));
    numbers.next_back().map_or(0, |n| n.trim().parse().unwrap())
}

#[test]
fn a_save_or_an_autosave_that_is_killed_loses_nothing_already_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.lum");
    let kills = std::env::var(KILLS).map_or(12, |n| n.parse().unwrap());
    let (mut torn, mut gaps) = (0, 0);
    for kill in 0..kills {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "save_until_killed", "--ignored", "--nocapture"])
            .env(PROJECT, &path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut said = BufReader::new(child.stdout.take().unwrap());
        let mut heard = String::new();
        while !heard.contains("autosaved ") {
            assert_ne!(said.read_line(&mut heard).unwrap(), 0, "{heard}");
        }
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let wait = u64::from(now.unwrap().subsec_micros()) % 60_000;
        std::thread::sleep(Duration::from_micros(wait));
        child.kill().unwrap();
        child.wait().unwrap();
        said.read_to_string(&mut heard).unwrap();
        let heard = heard.rsplit_once('\n').unwrap().0;

        let (doc, _) = open(&path).unwrap_or_else(|e| panic!("kill {kill}: {e}"));
        assert!(made(&doc) >= last(heard, "saved "), "kill {kill}");
        let copies = beside::autosaves(&path);
        let newest = open(&copies.first().expect("an autosave").1).unwrap().0;
        assert!(made(&newest) >= last(heard, "autosaved "), "kill {kill}");
        for (_, copy) in &copies {
            open(copy).unwrap_or_else(|e| panic!("kill {kill}, {}: {e}", copy.display()));
        }
        gaps += u32::from(copies[0].0 != 1);
        for path in [dir.path(), &dir.path().join("autosaves")]
            .into_iter()
            .flat_map(hidden)
        {
            torn += 1;
            std::fs::remove_file(path).unwrap();
        }
    }
    println!("{kills} kills: {torn} part way through a file, {gaps} part way through the copies");
}

fn hidden(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
    let hidden = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().starts_with('.');
    files.filter(hidden).collect()
}
