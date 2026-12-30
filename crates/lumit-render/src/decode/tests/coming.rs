use super::*;
use crate::decode::coming::Coming;
use crate::prefetch::Prefetched;
use lumit_media::sequence::MediaSource;
use std::sync::Arc;
use std::time::{Duration, Instant};

const GONE: &str = "Z:/definitely/not/here/gone.mp4";

fn job(item: Uuid, frame: usize) -> CompJob {
    CompJob {
        layer: Uuid::now_v7(),
        needs_host: true,
        at: 0.0,
        item,
        source: MediaSource::file(GONE),
        source_frame: frame,
        target_width: None,
        natural_w: 4,
        natural_h: 4,
        blend: None,
        flow: None,
        temporal: Vec::new(),
        flow_neighbours: Vec::new(),
        share: 1.0,
        slate: false,
        channels: None,
        shutter: Vec::new(),
        shutter_flow: None,
        cuts: Vec::new(),
    }
}

fn landing(item: Uuid, frame: usize) -> Prefetched {
    Prefetched {
        item,
        source: MediaSource::file(GONE),
        frame,
        target_width: None,
        decoded: lumit_media::decode::DecodedFrame {
            width: 4,
            height: 4,
            rgba: vec![7; 64],
            format: lumit_media::decode::PixelFormat::Srgb8,
        }
        .into(),
        held: None,
    }
}

#[test]
fn a_render_takes_the_frame_being_read_ahead_rather_than_reading_it_again() {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    let coming = Arc::new(Coming::new(rx));
    let (item, stream) = (Uuid::now_v7(), Uuid::now_v7());
    let mut pool = DecodePool::new();
    pool.read_from(&coming);

    coming.line_up(stream, &[(item, 4, None), (item, 5, None)]);
    let reader = {
        let coming = Arc::clone(&coming);
        std::thread::spawn(move || {
            for frame in [4, 5] {
                std::thread::sleep(Duration::from_millis(40));
                tx.send(landing(item, frame)).unwrap();
                coming.settle(stream, (item, frame, None));
            }
            tx
        })
    };
    let made = pool.decode_comp(Uuid::now_v7(), 5, &[job(item, 5)], 0, &|_| {});
    let Ok(made) = made else {
        panic!("the frame came from the reader");
    };
    let picture = made.layers[0].source.host().expect("pixels in memory");
    assert!(picture.iter().all(|b| *b == 7));
    let _tx = reader.join().unwrap();

    let since = Instant::now();
    coming.line_up(stream, &[(item, 6, None)]);
    coming.settle(stream, (item, 6, None));
    let none = pool.decode_comp(Uuid::now_v7(), 6, &[job(item, 6)], 0, &|_| {});
    assert!(none.is_err(), "a read that failed is left to the render");

    let far: Vec<_> = (100..120).map(|frame| (item, frame, None)).collect();
    coming.line_up(stream, &far);
    let none = pool.decode_comp(Uuid::now_v7(), 119, &[job(item, 119)], 0, &|_| {});
    assert!(none.is_err(), "a read a long way off is not waited for");
    assert!(since.elapsed() < Duration::from_millis(900));

    coming.close(stream);
    let none = pool.decode_comp(Uuid::now_v7(), 100, &[job(item, 100)], 0, &|_| {});
    assert!(none.is_err(), "a reader that has gone owes nothing");
}

#[test]
fn a_picture_every_frame_reads_is_kept_while_the_frames_go_by() {
    let item = Uuid::now_v7();
    let mut pool = DecodePool::new();
    pool.set_budget(4 * (64 + 16));
    let land = |pool: &mut DecodePool, frame| {
        let p = landing(item, frame);
        pool.preload(p.item, &p.source, p.frame, p.target_width, p.decoded);
    };
    land(&mut pool, 100);
    for frame in 1..9 {
        land(&mut pool, frame);
        let jobs = [job(item, frame), job(item, 100)];
        let made = pool.decode_comp(Uuid::now_v7(), frame, &jobs, 0, &|_| {});
        assert!(made.is_ok(), "{frame}");
    }
}
