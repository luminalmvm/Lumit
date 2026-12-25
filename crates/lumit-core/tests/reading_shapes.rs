#![allow(unsafe_code, clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use lumit_core::shape::modifier::{read_entries, ShapeEntry};
use serde_json::{json, Value};

struct Counted;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        MOST.fetch_max(live, Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

const LEVELS: usize = 50;
const NUMBERS: usize = 1 << 16;

#[test]
fn groups_inside_groups_are_not_copied_at_every_level() {
    let group = |inside: Value| {
        let id = "00000000-0000-0000-0000-000000000001";
        json!({ "id": id, "name": "Group", "entries": inside })
    };
    let mut held = group(json!([]));
    held["later"] = Value::from(vec![0; NUMBERS]);
    for _ in 1..LEVELS {
        held = group(Value::Array(vec![held]));
    }
    let held = Value::Array(vec![held]);
    let sent = held.clone();

    let before = LIVE.load(Relaxed);
    MOST.store(before, Relaxed);
    let read = read_entries(held).unwrap();
    let more = MOST.load(Relaxed).saturating_sub(before);
    assert_eq!(serde_json::to_value(&read).unwrap(), sent);

    let list = NUMBERS * std::mem::size_of::<Value>();
    assert!(more < 8 * list, "{more} bytes to read a list of {list}");

    let mut depth = 0;
    let mut entries = &read[..];
    while let [ShapeEntry::Group(group)] = entries {
        entries = &group.entries;
        depth += 1;
    }
    assert_eq!(depth, LEVELS);
}
