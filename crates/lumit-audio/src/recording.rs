use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};

static CAPTURING: AtomicBool = AtomicBool::new(false);

const LONGEST_WITHOUT_SAMPLES: Duration = if cfg!(target_os = "macos") {
    Duration::from_secs(5)
} else {
    Duration::MAX
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("No input device")]
    NoDevice,
    #[error("Input is in use")]
    Busy,
    #[error("Input could not be opened")]
    Device,
    #[error("Recording file could not be written")]
    File,
    #[error("No samples were recorded")]
    Empty,
}

pub struct Capture {
    shared: Arc<Input>,
    thread: Option<JoinHandle<Result<Take, CaptureError>>>,
    channels: usize,
    rate: u32,
}

pub struct Take {
    pub frames: usize,
    pub rate: u32,
    pub interrupted: bool,
}

struct CaptureSlot;

impl Drop for CaptureSlot {
    fn drop(&mut self) {
        CAPTURING.store(false, Ordering::Release);
    }
}

struct Input {
    first_ns: AtomicU64,
    samples: Box<[AtomicI16]>,
    written: AtomicUsize,
    read: AtomicUsize,
    peak: AtomicU32,
    stop: AtomicBool,
    interrupted: AtomicBool,
    closed: AtomicBool,
}

impl Input {
    fn new(capacity: usize) -> Self {
        Self {
            first_ns: AtomicU64::new(u64::MAX),
            samples: (0..capacity).map(|_| AtomicI16::new(0)).collect(),
            written: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            peak: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        }
    }

    fn push<T: Sample>(&self, samples: &[T])
    where
        i16: FromSample<T>,
    {
        if self.stop.load(Ordering::Acquire) || self.interrupted.load(Ordering::Relaxed) {
            return;
        }
        let written = self.written.load(Ordering::Relaxed);
        let queued = written - self.read.load(Ordering::Acquire);
        if samples.len() > self.samples.len() - queued {
            self.interrupted.store(true, Ordering::Release);
            return;
        }
        let mut peak = 0;
        for (index, sample) in samples.iter().copied().enumerate() {
            let sample = i16::from_sample(sample);
            self.samples[(written + index) % self.samples.len()].store(sample, Ordering::Relaxed);
            peak = peak.max(u32::from(sample.unsigned_abs()));
        }
        self.peak.fetch_max(peak, Ordering::Relaxed);
        self.written
            .store(written + samples.len(), Ordering::Release);
    }

    fn drain(&self, bytes: &mut Vec<u8>, limit: usize) -> usize {
        let read = self.read.load(Ordering::Relaxed);
        let count = (self.written.load(Ordering::Acquire) - read).min(limit);
        bytes.clear();
        for index in 0..count {
            let sample = self.samples[(read + index) % self.samples.len()].load(Ordering::Relaxed);
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        self.read.store(read + count, Ordering::Release);
        count
    }
}

impl Capture {
    pub fn start(path: PathBuf, device: Option<String>) -> Result<Self, CaptureError> {
        CAPTURING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .map_err(|_| CaptureError::Busy)?;
        let slot = CaptureSlot;
        let (ready, receive) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("lumit-microphone".into())
            .spawn(move || {
                let _slot = slot;
                let (stream, input, channels, rate) = match input_stream(device.as_deref()) {
                    Ok(input) => input,
                    Err(error) => {
                        _ = ready.send(Err(error));
                        return Err(error);
                    }
                };
                let mut wav = match Wav::new(&path, channels, rate) {
                    Ok(file) => file,
                    Err(_) => {
                        _ = ready.send(Err(CaptureError::File));
                        return Err(CaptureError::File);
                    }
                };
                if stream.play().is_err() {
                    drop(wav);
                    _ = std::fs::remove_file(&path);
                    _ = ready.send(Err(CaptureError::Device));
                    return Err(CaptureError::Device);
                }
                if ready
                    .send(Ok((Arc::clone(&input), channels, rate)))
                    .is_err()
                {
                    input.stop.store(true, Ordering::Release);
                }
                let result = capture(stream, &input, &mut wav, LONGEST_WITHOUT_SAMPLES);
                input.closed.store(true, Ordering::Release);
                if matches!(result, Err(CaptureError::Empty)) {
                    drop(wav);
                    _ = std::fs::remove_file(&path);
                }
                result
            })
            .map_err(|_| CaptureError::Device)?;
        let (shared, channels, rate) = receive.recv().map_err(|_| CaptureError::Device)??;
        Ok(Self {
            shared,
            thread: Some(thread),
            channels: usize::from(channels),
            rate,
        })
    }

    pub fn first_sample(&self) -> Option<u64> {
        let when = self.shared.first_ns.load(Ordering::Acquire);
        (when != u64::MAX).then_some(when)
    }

    pub fn frames(&self) -> usize {
        self.shared.written.load(Ordering::Acquire) / self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn level(&self) -> f32 {
        self.shared.peak.swap(0, Ordering::Relaxed) as f32 / 32768.0
    }

    pub fn interrupted(&self) -> bool {
        self.shared.interrupted.load(Ordering::Acquire)
            || self.shared.closed.load(Ordering::Acquire)
    }

    pub fn finish(mut self) -> Result<Take, CaptureError> {
        self.shared.stop.store(true, Ordering::Release);
        self.thread
            .take()
            .ok_or(CaptureError::Device)?
            .join()
            .map_err(|_| CaptureError::Device)?
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

pub fn input_devices() -> Vec<String> {
    let mut names: Vec<_> = cpal::default_host()
        .input_devices()
        .into_iter()
        .flatten()
        .filter_map(|device| device.name().ok())
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn refused() -> bool {
    use objc2::{class, msg_send, runtime::AnyObject};
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: *const AnyObject;
    }
    // SAFETY: a class method that takes a constant string and answers a number.
    let status: isize = unsafe {
        msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio]
    };
    matches!(status, 1 | 2)
}

#[cfg(not(target_os = "macos"))]
fn refused() -> bool {
    false
}

fn input_stream(name: Option<&str>) -> Result<(cpal::Stream, Arc<Input>, u16, u32), CaptureError> {
    if refused() {
        return Err(CaptureError::Device);
    }
    let host = cpal::default_host();
    let device = match name {
        Some(name) => host.input_devices().ok().and_then(|mut devices| {
            devices.find(|device| device.name().is_ok_and(|candidate| candidate == name))
        }),
        None => host.default_input_device(),
    }
    .ok_or(CaptureError::NoDevice)?;
    let supported = device
        .default_input_config()
        .map_err(|_| CaptureError::Device)?;
    let config = supported.config();
    let rate = config.sample_rate.0;
    let channels = config.channels;
    if rate == 0 || channels == 0 || channels > 32 || rate > 384_000 {
        return Err(CaptureError::Device);
    }
    let input = Arc::new(Input::new(rate as usize * usize::from(channels)));
    let stream = match supported.sample_format() {
        SampleFormat::I8 => build::<i8>(&device, &config, &input),
        SampleFormat::I16 => build::<i16>(&device, &config, &input),
        SampleFormat::I32 => build::<i32>(&device, &config, &input),
        SampleFormat::I64 => build::<i64>(&device, &config, &input),
        SampleFormat::U8 => build::<u8>(&device, &config, &input),
        SampleFormat::U16 => build::<u16>(&device, &config, &input),
        SampleFormat::U32 => build::<u32>(&device, &config, &input),
        SampleFormat::U64 => build::<u64>(&device, &config, &input),
        SampleFormat::F32 => build::<f32>(&device, &config, &input),
        SampleFormat::F64 => build::<f64>(&device, &config, &input),
        _ => return Err(CaptureError::Device),
    }
    .map_err(|_| CaptureError::Device)?;
    Ok((stream, input, channels, rate))
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    input: &Arc<Input>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    i16: FromSample<T>,
{
    let _ = crate::nanos();
    let writer = Arc::clone(input);
    let error = Arc::clone(input);
    device.build_input_stream(
        config,
        move |samples: &[T], info| {
            if !samples.is_empty() && writer.written.load(Ordering::Relaxed) == 0 {
                let stamp = info.timestamp();
                let first = crate::transport::capture_time(
                    crate::nanos(),
                    stamp.callback.duration_since(&stamp.capture),
                );
                writer.first_ns.store(first, Ordering::Release);
            }
            writer.push(samples);
        },
        move |_| error.interrupted.store(true, Ordering::Release),
        None,
    )
}

fn capture<S>(
    stream: S,
    input: &Input,
    wav: &mut Wav,
    longest: Duration,
) -> Result<Take, CaptureError> {
    let block = usize::from(wav.channels) * 4096;
    let mut buffer = Vec::with_capacity(block * 2);
    let mut heard = Instant::now();
    while !input.stop.load(Ordering::Acquire) && !input.interrupted.load(Ordering::Acquire) {
        if input.drain(&mut buffer, block) == 0 {
            if heard.elapsed() > longest {
                input.interrupted.store(true, Ordering::Release);
            }
            thread::sleep(Duration::from_millis(8));
        } else {
            heard = Instant::now();
            if wav.append(&buffer).is_err() {
                input.interrupted.store(true, Ordering::Release);
            }
        }
    }
    drop(stream);
    while input.drain(&mut buffer, block) > 0 {
        if wav.append(&buffer).is_err() {
            input.interrupted.store(true, Ordering::Release);
            break;
        }
    }
    if wav.finish().is_err() {
        input.interrupted.store(true, Ordering::Release);
    }
    let frames = wav.frames();
    if frames == 0 {
        return Err(CaptureError::Empty);
    }
    Ok(Take {
        frames,
        rate: wav.rate,
        interrupted: input.interrupted.load(Ordering::Acquire),
    })
}

struct Wav<F = File> {
    file: F,
    channels: u16,
    rate: u32,
    bytes: u32,
    told: u32,
}

impl Wav {
    fn new(path: &std::path::Path, channels: u16, rate: u32) -> std::io::Result<Self> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        Self::on(file, channels, rate)
    }

    fn finish(&mut self) -> std::io::Result<()> {
        self.tell()?;
        self.file.sync_all()
    }
}

impl<F: Write + Seek> Wav<F> {
    fn on(mut file: F, channels: u16, rate: u32) -> std::io::Result<Self> {
        file.write_all(&header(channels, rate, 0))?;
        Ok(Self {
            file,
            channels,
            rate,
            bytes: 0,
            told: 0,
        })
    }

    fn frames(&self) -> usize {
        self.bytes as usize / (usize::from(self.channels) * 2)
    }

    fn append(&mut self, mut data: &[u8]) -> std::io::Result<()> {
        if data.len() as u64 + u64::from(self.bytes) > u64::from(u32::MAX - 36) {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        while !data.is_empty() {
            match self.file.write(data) {
                Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                Ok(count) => {
                    self.bytes += count as u32;
                    data = &data[count..];
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        if self.bytes - self.told >= self.rate * u32::from(self.channels) * 2 {
            self.tell()?;
        }
        Ok(())
    }

    fn tell(&mut self) -> std::io::Result<()> {
        let bytes = (self.frames() * usize::from(self.channels) * 2) as u32;
        self.file.seek(SeekFrom::Start(0))?;
        self.file
            .write_all(&header(self.channels, self.rate, bytes))?;
        self.file.seek(SeekFrom::End(0))?;
        self.told = self.bytes;
        Ok(())
    }
}

fn header(channels: u16, rate: u32, bytes: u32) -> [u8; 44] {
    let mut data =
        *b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\x10\0data\0\0\0\0";
    data[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    data[22..24].copy_from_slice(&channels.to_le_bytes());
    data[24..28].copy_from_slice(&rate.to_le_bytes());
    data[28..32].copy_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    data[32..34].copy_from_slice(&(channels * 2).to_le_bytes());
    data[40..44].copy_from_slice(&bytes.to_le_bytes());
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::tests::Scratch;

    #[test]
    fn queued_samples_are_recovered_when_capture_is_interrupted(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let scratch = Scratch::new("recording");
        let path = scratch.0.join("take.wav");
        let mut wav = Wav::new(&path, 1, 48_000)?;
        let input = Input::new(4);
        input.push(&[10i16, -20]);
        let mut bytes = vec![];
        assert_eq!(input.drain(&mut bytes, 1), 1);
        assert_eq!(bytes, 10i16.to_le_bytes());
        wav.append(&bytes)?;
        input.push(&[30i16, -40, 50]);
        input.push(&[60i16]);
        assert!(input.interrupted.load(Ordering::Acquire));
        assert_eq!(input.drain(&mut bytes, 4), 4);
        let recover = bytes
            .chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect::<Vec<_>>();
        assert_eq!(recover, [-20, 30, -40, 50]);
        wav.append(&bytes)?;
        wav.finish()?;
        drop(wav);
        let audio = lumit_media::audio::decode_all(&path, 48_000)?;
        assert_eq!(audio.frames(), 5);
        Ok(())
    }

    #[test]
    fn a_microphone_that_goes_quiet_without_an_error_ends_the_take(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let scratch = Scratch::new("recording-stopped");
        let mut wav = Wav::new(&scratch.0.join("take.wav"), 1, 48_000)?;
        let input = Arc::new(Input::new(480));
        let person = Arc::clone(&input);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(5));
            person.stop.store(true, Ordering::Release);
        });
        input.push(&[0i16; 480]);
        let take = capture((), &input, &mut wav, Duration::from_millis(50))?;
        assert_eq!(take.frames, 480);
        assert!(take.interrupted);
        Ok(())
    }

    struct Full {
        file: File,
        room: usize,
    }

    impl Write for Full {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let at = self.file.stream_position()? as usize;
            let room = self.room.saturating_sub(at).min(data.len());
            if room == 0 {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.file.write(&data[..room])
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.file.flush()
        }
    }

    impl Seek for Full {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.file.seek(to)
        }
    }

    #[test]
    fn a_take_plays_as_far_as_the_disk_or_a_crash_let_it() -> Result<(), Box<dyn std::error::Error>>
    {
        let scratch = Scratch::new("recording-cut-short");
        let path = scratch.0.join("full.wav");
        let file = Full {
            file: File::create(&path)?,
            room: 44 + 4 * 700 + 3,
        };
        let mut wav = Wav::on(file, 2, 48_000)?;
        let block = [1u8; 4 * 512];
        wav.append(&block)?;
        assert!(wav.append(&block).is_err());
        assert_eq!(wav.frames(), 700);
        wav.tell()?;
        drop(wav);
        assert_eq!(lumit_media::audio::decode_all(&path, 48_000)?.frames(), 700);

        let path = scratch.0.join("crash.wav");
        let mut wav = Wav::new(&path, 1, 8_000)?;
        for _ in 0..5 {
            wav.append(&[1u8; 2 * 4_096])?;
        }
        drop(wav);
        assert_eq!(
            lumit_media::audio::decode_all(&path, 8_000)?.frames(),
            4 * 4_096
        );
        Ok(())
    }
}
