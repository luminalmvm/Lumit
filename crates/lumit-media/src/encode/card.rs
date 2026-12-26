use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;

use super::{write_video_frame, Encoder, VideoTrack};
use crate::MediaError;

const ONE: i64 = 1 << 16;
const WEIGHT: i64 = 1 << 15;

fn nearest(a: i64, b: i64) -> i64 {
    let half = b.abs() / 2;
    if (a >= 0) == (b >= 0) {
        (a.abs() + half) / b.abs()
    } else {
        -((a.abs() + half) / b.abs())
    }
}

fn weights([vr, ub, ug, vg]: [i64; 4], default: bool) -> Option<[[i32; 3]; 3]> {
    if default {
        let share = |v: f64, range: f64| {
            let whole = (v.abs() * range / 255.0 * WEIGHT as f64 + 0.5) as i32;
            if v < 0.0 {
                -whole
            } else {
                whole
            }
        };
        return Some([
            [0.299, 0.587, 0.114].map(|v| share(v, 219.0)),
            [-0.169, -0.331, 0.5].map(|v| share(v, 224.0)),
            [0.5, -0.419, -0.081].map(|v| share(v, 224.0)),
        ]);
    }
    let w = nearest(ONE * ONE * -ug, ub);
    let v = nearest(ONE * ONE * -vg, vr);
    let z = ONE * ONE - w - v;
    let cy = nearest(ONE * 255 / 219 * z, ONE);
    let cu = nearest(ub * z, ONE);
    let cv = nearest(vr * z, ONE);
    let full = WEIGHT * ONE * ONE;
    let out = [
        [
            -nearest(WEIGHT * v, cy),
            nearest(full, cy),
            -nearest(WEIGHT * w, cy),
        ],
        [
            nearest(WEIGHT * v, cu),
            -nearest(full, cu),
            nearest(WEIGHT * (z + w), cu),
        ],
        [
            nearest(WEIGHT * (v + z), cv),
            -nearest(full, cv),
            nearest(WEIGHT * w, cv),
        ],
    ];
    let mut small = [[0; 3]; 3];
    for (row, wide) in small.iter_mut().zip(out) {
        for (to, from) in row.iter_mut().zip(wide) {
            *to = i32::try_from(from).ok()?;
        }
    }
    Some(small)
}

fn table(cs: i32) -> [i64; 4] {
    // SAFETY: libswscale answers any number with one of its own static tables of four.
    #[allow(unsafe_code)]
    let four = unsafe { *ffi::sws_getCoefficients(cs).cast::<[i32; 4]>() };
    four.map(i64::from)
}

fn takes_planes(track: &VideoTrack) -> bool {
    cfg!(target_arch = "x86_64")
        && matches!(&track.input, super::VideoInput::Cpu {source, encode_pix_fmt: ffi::AV_PIX_FMT_YUV420P, ..} if source.format == ffi::AV_PIX_FMT_RGBA)
        && track.width % 2 == 0
        && track.height % 2 == 0
        && track.height >= 16
}

fn copy_plane(
    to: *mut u8,
    stride: i32,
    from: &[u8],
    row: usize,
    (width, height): (usize, usize),
) -> Result<(), MediaError> {
    let short = || MediaError::Ffmpeg("a plane does not fit its frame".into());
    let stride = usize::try_from(stride).map_err(|_| short())?;
    if to.is_null() || stride < width || row < width || from.len() < row * height {
        return Err(short());
    }
    for (y, line) in from.chunks_exact(row).take(height).enumerate() {
        // SAFETY: libav gave the plane `stride` bytes for each of its `height` rows, and the row was checked to fit in both.
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::copy_nonoverlapping(line.as_ptr(), to.add(y * stride), width);
        }
    }
    Ok(())
}

impl Encoder {
    #[must_use]
    pub fn plane_weights(&self) -> Option<[[i32; 3]; 3]> {
        let track = self.video.as_ref().filter(|track| takes_planes(track))?;
        let four = table(crate::probe::yuv_matrix(track.colour.av().2, track.height));
        weights(four, four == table(ffi::SWS_CS_DEFAULT as i32))
    }

    pub fn write_planes(
        &mut self,
        planes: &[u8],
        (luma, chroma): (usize, usize),
    ) -> Result<(), MediaError> {
        let Self { output, video, .. } = self;
        let Some(track) = video.as_mut().filter(|track| takes_planes(track)) else {
            return Err(MediaError::Ffmpeg(
                "this export does not take planes".into(),
            ));
        };
        let size = |v: i32| usize::try_from(v).unwrap_or(0);
        let (width, height) = (size(track.width), size(track.height));
        let (half, rows) = (width / 2, height / 2);
        if planes.len() != luma * height + chroma * rows * 2 {
            return Err(MediaError::Ffmpeg("the planes are the wrong size".into()));
        }
        let (y, colour) = planes.split_at(luma * height);
        let (u, v) = colour.split_at(chroma * rows);
        let mut frame = AVFrame::new();
        frame.set_width(track.width);
        frame.set_height(track.height);
        frame.set_format(ffi::AV_PIX_FMT_YUV420P);
        frame
            .alloc_buffer()
            .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
        copy_plane(frame.data[0], frame.linesize[0], y, luma, (width, height))?;
        copy_plane(frame.data[1], frame.linesize[1], u, chroma, (half, rows))?;
        copy_plane(frame.data[2], frame.linesize[2], v, chroma, (half, rows))?;
        write_video_frame(track, output, frame)
    }
}
