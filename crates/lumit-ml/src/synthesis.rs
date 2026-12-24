//! The frame between two real ones, painted by a model (docs/impl/addons.md
//! §6.3).
//!
//! Retime's Flow already invents that frame by measuring how everything moved
//! and warping the two neighbours along the measurement. A synthesis model
//! paints it instead: two frames and a phase in, one frame out, no motion
//! field anywhere. That is why it slots in at the synthesis level and nowhere
//! else, and why Motion blur and Datamosh keep the built-in engine's vectors
//! whatever a layer's engine row says.
//!
//! # Thread role and contract
//!
//! A [`Synthesis`] owns its session and is never shared: a run is an FFI call
//! that may hold the GPU, and 14-ENGINEERING-RULES §1.3 forbids holding a lock
//! across one. The decode pool that owns it runs one frame at a time on its own
//! thread. Nothing here is cancellable part way; a single run of one frame is
//! the smallest unit, exactly as §9 says.

use crate::{
    error::MlError,
    manifest::{Arch, Rife, Task},
    runtime,
    session::{Prefer, Session},
    store, tensor,
};

#[derive(Debug)]
pub struct Synthesis {
    session: Session,
    names: Rife,
    identity: [u8; 32],
}

impl Synthesis {
    /// Open the installed synthesis pack.
    ///
    /// # Errors
    ///
    /// [`MlError::RuntimeMissing`] when no model runtime is installed,
    /// [`MlError::PackMissing`] when nothing installed does synthesis, and
    /// whatever [`Session::open`] answers for a pack that is there and will
    /// not open. Each is a calm sentence on the Flow group's engine row, never
    /// a silent fall back to the built-in engine (§9, and docs/08 §3.1's rule
    /// that a chosen engine is never quietly swapped).
    pub fn open() -> Result<Self, MlError> {
        if matches!(runtime::status(), runtime::RuntimeStatus::Missing) {
            return Err(MlError::RuntimeMissing);
        }
        let installed =
            store::find(Task::Synthesis).ok_or(MlError::PackMissing(Task::Synthesis))?;
        let Some(Arch::Rife(names)) = installed.manifest.model.as_ref().map(|model| &model.arch)
        else {
            // The manifest parser holds task and arch to each other, so this
            // is a pack claiming synthesis with a family that does something
            // else, which only a hand-written manifest can be.
            return Err(MlError::PackUnreadable);
        };
        let names = names.clone();
        let identity = store::identity(&installed.manifest);
        let session = Session::open(&installed.path, &names.file, Prefer::Platform)?;
        Ok(Synthesis {
            session,
            names,
            identity,
        })
    }

    /// What this pack is, for the frame key every picture it paints is filed
    /// under (§7). Two packs, or two versions of one, never share it.
    #[must_use]
    pub fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub fn provider(&self) -> &'static str {
        self.session.provider()
    }

    /// Paint the frame `phi` of the way from `a` to `b`, both RGBA bytes at
    /// `width` by `height`.
    ///
    /// The model was trained on three channels, so frames with anything
    /// see-through in them are painted twice, alpha as a grey picture.
    ///
    /// # Errors
    ///
    /// [`MlError::ShapeMismatch`] when the model hands back something that is
    /// not the frame that was asked for, and [`MlError::ModelFailed`] with
    /// ONNX Runtime's own words for a run it refuses.
    pub fn synthesise(
        &mut self,
        a: &[u8],
        b: &[u8],
        width: usize,
        height: usize,
        phi: f32,
    ) -> Result<Vec<u8>, MlError> {
        if let Some(frame) = endpoint(a, b, phi) {
            return Ok(frame.to_vec());
        }
        let pixels = width.checked_mul(height).ok_or(MlError::ShapeMismatch)?;
        let bytes = pixels.checked_mul(8).ok_or(MlError::ShapeMismatch)?;
        let deep = a.len() == bytes;
        if pixels == 0 || a.len() != b.len() || (!deep && a.len() != bytes / 2) {
            return Err(MlError::ShapeMismatch);
        }
        with_alpha((a, b), deep, |a, b| {
            self.paint((a, b), (width, height), deep, phi)
        })
    }

    fn paint(
        &mut self,
        (a, b): (&[u8], &[u8]),
        (width, height): (usize, usize),
        deep: bool,
        phi: f32,
    ) -> Result<Vec<u8>, MlError> {
        let pixels = width * height;
        // Grown to what the graph's own downsampling divides evenly, by
        // repeating the edge: a black border is an edge the model sees and
        // invents motion along.
        let multiple = self.names.multiple as usize;
        let pack = |rgba: &[u8]| {
            if deep {
                tensor::pack_u16(rgba, pixels)
            } else {
                tensor::pack_u8(rgba, width, height, None)
            }
        };
        let (first, grown_width, grown_height) = tensor::pad(&pack(a), width, height, 3, multiple);
        let (second, ..) = tensor::pad(&pack(b), width, height, 3, multiple);
        let shape = [1, 3, grown_height, grown_width];
        let step = [phi];
        let outputs = self.session.run(&[
            (self.names.img0.as_str(), &shape, first.as_slice()),
            (self.names.img1.as_str(), &shape, second.as_slice()),
            (self.names.timestep.as_str(), &[1], &step),
        ])?;

        let (_, out_shape, painted) = outputs
            .iter()
            .find(|(name, _, _)| *name == self.names.output)
            .ok_or(MlError::ShapeMismatch)?;
        if painted.len() < 3 * grown_width * grown_height || out_shape.len() != 4 {
            return Err(MlError::ShapeMismatch);
        }
        let cropped = tensor::crop(painted, grown_width, grown_height, width, height, 3);
        Ok(if deep {
            tensor::unpack_u16(&cropped, pixels)
        } else {
            tensor::unpack_u8(&cropped, width, height, None)
        })
    }
}

fn with_alpha(
    (a, b): (&[u8], &[u8]),
    deep: bool,
    mut paint: impl FnMut(&[u8], &[u8]) -> Result<Vec<u8>, MlError>,
) -> Result<Vec<u8>, MlError> {
    let (size, full) = if deep { (2, 65535.0) } else { (1, 255.0) };
    let read = |v: &[u8]| {
        if deep {
            f32::from(u16::from_le_bytes([v[0], v[1]]))
        } else {
            f32::from(v[0])
        }
    };
    let write = |v: &mut [u8], value: f32| {
        let code = (value.round() as u16).to_le_bytes();
        v.copy_from_slice(&code[..size]);
    };
    let alpha = |px: &[u8]| read(&px[size * 3..]);
    let solid = |f: &[u8]| f.chunks_exact(size * 4).all(|px| alpha(px) >= full);
    if solid(a) && solid(b) {
        return paint(a, b);
    }
    let split = |frame: &[u8]| {
        let (mut colour, mut cover) = (frame.to_vec(), frame.to_vec());
        let pairs = colour.chunks_exact_mut(size * 4);
        for (colour, cover) in pairs.zip(cover.chunks_exact_mut(size * 4)) {
            let a = alpha(colour);
            for c in 0..4 {
                let at = c * size..(c + 1) * size;
                let own = read(&colour[at.clone()]) * a / full;
                write(&mut colour[at.clone()], if c < 3 { own } else { full });
                write(&mut cover[at], if c < 3 { a } else { full });
            }
        }
        (colour, cover)
    };
    let ((colour_a, cover_a), (colour_b, cover_b)) = (split(a), split(b));
    let mut out = paint(&colour_a, &colour_b)?;
    let cover = paint(&cover_a, &cover_b)?;
    for (px, cover) in out
        .chunks_exact_mut(size * 4)
        .zip(cover.chunks_exact(size * 4))
    {
        let a = read(cover);
        for c in px.chunks_exact_mut(size).take(3) {
            let own = read(c) * full / a.max(1.0);
            write(c, own.min(full));
        }
        write(&mut px[size * 3..], a);
    }
    Ok(out)
}

/// The frame already in hand when `phi` is at either end.
///
/// At or below zero the answer is the first frame and at or above one it is
/// the second, bit for bit, and the model is never asked for a picture that is
/// already in hand. The built-in engine promises exactly this, so both engines
/// answer the same at the ends whatever else they disagree about
/// (docs/impl/addons.md §6.3). A phase that is not a number is not a phase at
/// all, and it reads as the first frame.
#[must_use]
pub fn endpoint<'f>(a: &'f [u8], b: &'f [u8], phi: f32) -> Option<&'f [u8]> {
    if phi.is_nan() || phi <= 0.0 {
        return Some(a);
    }
    if phi >= 1.0 {
        return Some(b);
    }
    None
}

#[must_use]
pub fn installed_identity() -> Option<[u8; 32]> {
    store::installed_identity(Task::Synthesis)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_cut_out_stays_a_cut_out() {
        let average = |a: &[u8], b: &[u8]| {
            let of = |(a, b): (&[u8], &[u8])| {
                let both = [a, b].map(|v| u32::from(u16::from_le_bytes([v[0], v[1]])));
                ((both[0] + both[1]) / 2) as u16
            };
            let pairs = a.chunks_exact(2).zip(b.chunks_exact(2));
            Ok(pairs.flat_map(|p| of(p).to_le_bytes()).collect())
        };
        let deep = |px: [u16; 4]| px.map(u16::to_le_bytes).concat();
        let (red, clear) = (deep([65535, 0, 0, 65535]), deep([0; 4]));
        let made = with_alpha((&red, &clear), true, average).unwrap();
        assert_eq!(made, deep([65535, 0, 0, 32767]));
        let mut runs = 0;
        let made = with_alpha((&red, &red), true, |a, _| {
            runs += 1;
            Ok(a.to_vec())
        });
        assert_eq!((made.unwrap(), runs), (red, 1));
    }

    fn a_rife_manifest(id: &str, version: &str, bytes: u64, digest: &str) -> String {
        format!(
            r#"{{"format":1,"id":"{id}","kind":"model","name":"RIFE",
               "version":"{version}","licence":"MIT","size":{bytes},
               "platforms":{{"any":{{"downloads":[
                 {{"url":"https://example.invalid/rife.onnx","sha256":"{digest}",
                   "size":{bytes},"unpack":"file","dest":"rife.onnx"}}]}}}},
               "model":{{"task":"synthesis","arch":"rife","file":"rife.onnx",
                         "img0":"img0","img1":"img1","timestep":"timestep",
                         "output":"output","multiple":32}}}}"#
        )
    }

    #[test]
    fn a_pack_names_itself_stably_and_apart_from_every_other() {
        let one = "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10c";
        let two = "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10d";
        let of = |id: &str, version: &str, digest: &str| {
            store::identity(
                &crate::manifest::parse(&a_rife_manifest(id, version, 12, digest)).unwrap(),
            )
        };
        let base = of("rife", "1.0", one);
        assert_eq!(base, of("rife", "1.0", one), "the same pack twice");
        assert_ne!(base, of("rife", "1.1", one), "a newer version");
        assert_ne!(base, of("rife-alt", "1.0", one), "another pack");
        assert_ne!(base, of("rife", "1.0", two), "another file");
        assert_ne!(base, [0u8; 32], "and it is not nothing");
    }

    /// **A pack with nothing to run it names nothing.** The frame key is what
    /// this answer becomes, so naming the pack while the built-in engine is the
    /// thing actually painting files those frames under a model that never
    /// touched them, and installing the runtime then serves them straight back
    /// (§7).
    #[test]
    fn a_pack_with_no_runtime_to_run_it_names_nothing() {
        let _serial = crate::test_support::serially();
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("rife");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("rife.onnx"), [0u8; 12]).unwrap();
        let digest = "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10c";
        std::fs::write(
            home.join(store::MANIFEST_FILE),
            a_rife_manifest("rife", "4.9", 12, digest),
        )
        .unwrap();
        store::with_dir(Some(root.path().to_path_buf()));

        let named = installed_identity();
        let runtime = runtime::status();
        let again = installed_identity();
        store::with_dir(None);

        assert_eq!(named, again, "the same folder is the same answer");
        if matches!(runtime, runtime::RuntimeStatus::Missing) {
            assert!(
                named.is_none(),
                "nothing on this machine can run the pack, so nothing is named"
            );
        } else {
            assert!(named.is_some(), "the pack is installed and it can run");
        }
    }

    fn real_rife() -> Option<PathBuf> {
        let packs = crate::test_support::packs_dir()?;
        let file = packs.join("rife49_ensemble_True_scale_1_sim.onnx");
        file.is_file().then_some(file)
    }

    fn square(x: usize, side: usize) -> Vec<u8> {
        let mut rgba = vec![0u8; 4 * side * side];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        for y in 100..140 {
            for column in x..x + 40 {
                let at = 4 * (y * side + column);
                rgba[at..at + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        rgba
    }

    fn centre(rgba: &[u8], side: usize) -> f64 {
        let mut sum = 0.0;
        let mut count = 0.0;
        for (index, pixel) in rgba.chunks_exact(4).enumerate() {
            if pixel[0] > 128 {
                sum += (index % side) as f64;
                count += 1.0;
            }
        }
        if count == 0.0 {
            return -1.0;
        }
        sum / count
    }

    #[test]
    fn the_real_model_paints_the_square_between_the_two_frames() {
        let (Some(runtime_dir), Some(model)) = (crate::test_support::runtime_dir(), real_rife())
        else {
            runtime::no_runtime();
            return;
        };
        runtime::load(&runtime_dir).expect("the runtime would not load");

        let _serial = crate::test_support::serially();
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("rife");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::copy(&model, home.join("rife.onnx")).unwrap();
        let size = std::fs::metadata(home.join("rife.onnx")).unwrap().len();
        let digest = "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10c";
        std::fs::write(
            home.join(store::MANIFEST_FILE),
            a_rife_manifest("rife", "4.9", size, digest),
        )
        .unwrap();
        store::with_dir(Some(root.path().to_path_buf()));

        let mut synthesis = Synthesis::open().expect("the pack would not open");
        assert_eq!(
            synthesis.identity(),
            installed_identity().expect("the pack is installed"),
            "the open pack and the key agree about which pack it is"
        );

        let side = 256;
        let (first, second) = (square(60, side), square(68, side));
        let painted = synthesis
            .synthesise(&first, &second, side, side, 0.5)
            .unwrap();
        assert_eq!(painted.len(), first.len(), "a frame of the size asked for");
        assert!(
            painted.chunks_exact(4).all(|pixel| pixel[3] == 255),
            "opaque, because the model has nothing to say about alpha"
        );

        let (was, is, now) = (
            centre(&first, side),
            centre(&painted, side),
            centre(&second, side),
        );
        assert!(
            is > was + 1.0 && is < now - 1.0,
            "the square landed at {is}, and the two frames have it at {was} and {now}"
        );

        assert_eq!(
            synthesis
                .synthesise(&first, &second, side, side, 0.0)
                .unwrap(),
            first
        );
        assert_eq!(
            synthesis
                .synthesise(&first, &second, side, side, 1.0)
                .unwrap(),
            second
        );
        store::with_dir(None);
    }
}
