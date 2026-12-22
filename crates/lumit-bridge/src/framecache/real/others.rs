use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use web_time::Instant;

use windows::core::{w, PWSTR};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_MORE_DATA,
};

const EVERY: Duration = Duration::from_millis(500);
const IDLE: Duration = Duration::from_secs(3);

static WANTED: Mutex<((i32, u32), Option<Instant>)> = Mutex::new(((0, 0), None));
static SEEN: Mutex<Option<((i32, u32), u64)>> = Mutex::new(None);
static WATCHING: AtomicBool = AtomicBool::new(false);

struct Query {
    query: isize,
    counter: isize,
}

impl Query {
    fn open() -> Option<Self> {
        let mut query = 0isize;
        // SAFETY: plain PDH call writing into a local; the handle is kept only
        // when the call succeeds.
        if unsafe { PdhOpenQueryW(PWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let mut q = Query { query, counter: 0 };
        // SAFETY: the query is open and owned here; the counter handle is
        // written into a field of the query it belongs to.
        let added = unsafe {
            PdhAddEnglishCounterW(
                q.query,
                w!("\\GPU Adapter Memory(*)\\Dedicated Usage"),
                0,
                &mut q.counter,
            )
        };
        (added == 0).then_some(q)
    }

    fn used(&self, luid: (i32, u32)) -> Option<u64> {
        let prefix = format!("luid_0x{:08x}_0x{:08x}", luid.0 as u32, luid.1);
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: the two-call pattern: the first asks for the size, the
        // second fills a buffer of at least that many bytes, aligned for the
        // item type; names are read only within the count returned.
        unsafe {
            PdhCollectQueryData(self.query);
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                None,
            ) != PDH_MORE_DATA
            {
                return None;
            }
            let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> =
                Vec::with_capacity((size as usize).div_ceil(item) + 1);
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                Some(buf.as_mut_ptr()),
            ) != 0
            {
                return None;
            }
            buf.set_len((count as usize).min(buf.capacity()));
            Some(
                buf.iter()
                    .filter(|it| {
                        it.szName
                            .to_string()
                            .is_ok_and(|n| n.to_ascii_lowercase().starts_with(&prefix))
                    })
                    .map(|it| u64::try_from(it.FmtValue.Anonymous.largeValue).unwrap_or(0))
                    .sum(),
            )
        }
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query was opened by `open` and is closed once, here.
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

fn watch() {
    let Some(query) = Query::open() else {
        WATCHING.store(false, Ordering::Release);
        return;
    };
    loop {
        let (luid, asked) = *WANTED.lock().unwrap_or_else(|p| p.into_inner());
        if asked.is_none_or(|at| at.elapsed() > IDLE) {
            WATCHING.store(false, Ordering::Release);
            return;
        }
        let used = query.used(luid);
        *SEEN.lock().unwrap_or_else(|p| p.into_inner()) = used.map(|used| (luid, used));
        std::thread::sleep(EVERY);
    }
}

pub(super) fn card_used_by_all(luid: (i32, u32)) -> Option<u64> {
    *WANTED.lock().unwrap_or_else(|p| p.into_inner()) = (luid, Some(Instant::now()));
    if !WATCHING.swap(true, Ordering::AcqRel) {
        let started = std::thread::Builder::new()
            .name("lumit-card-use".into())
            .spawn(watch);
        if started.is_err() {
            WATCHING.store(false, Ordering::Release);
        }
    }
    let seen = *SEEN.lock().unwrap_or_else(|p| p.into_inner());
    seen.filter(|(at, _)| *at == luid).map(|(_, used)| used)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_card_counter_opens_reads_and_closes() {
        if let Some(query) = super::Query::open() {
            let _ = query.used((0, 0));
        }
    }
}
