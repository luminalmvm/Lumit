#![allow(unsafe_code)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetRawCounterValue,
    PdhOpenQueryW, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_RAW_COUNTER,
};

struct Query(isize);

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.0) };
    }
}

fn observe(adapter: (u64, u32), used: Arc<AtomicU64>, stop: mpsc::Receiver<()>) {
    let (luid, node) = adapter;
    let path: Vec<u16> = format!(
        r"\GPU Adapter Memory(luid_0x{:08X}_0x{:08X}_phys_{node})\Dedicated Usage",
        luid >> 32,
        luid as u32
    )
    .encode_utf16()
    .chain([0])
    .collect();
    let mut handle = 0;
    if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) } != 0 {
        return;
    }
    let query = Query(handle);
    let mut counter = 0;
    if unsafe { PdhAddEnglishCounterW(query.0, PCWSTR(path.as_ptr()), 0, &mut counter) } != 0 {
        return;
    }
    loop {
        let mut sample = PDH_RAW_COUNTER::default();
        let valid = unsafe {
            PdhCollectQueryData(query.0) == 0
                && PdhGetRawCounterValue(counter, None, &mut sample) == 0
        } && matches!(
            sample.CStatus,
            PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
        );
        let value = if valid {
            sample.FirstValue.max(0) as u64
        } else {
            0
        };
        used.store(value, Ordering::Relaxed);
        if !matches!(
            stop.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            return;
        }
    }
}

pub(super) struct Usage {
    used: Arc<AtomicU64>,
    _stop: mpsc::SyncSender<()>,
}

impl Usage {
    pub(super) fn start(adapter: (u64, u32)) -> Self {
        let used = Arc::new(AtomicU64::default());
        let target = used.clone();
        let (stop, closed) = mpsc::sync_channel(0);
        let _ = std::thread::Builder::new()
            .name("card-memory".into())
            .spawn(move || observe(adapter, target, closed));
        Self { used, _stop: stop }
    }

    pub(super) fn bytes(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}
