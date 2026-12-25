use std::path::Path;

use super::svg::{import_drawing, Drawing, SvgLayers};
use super::Imported;
use crate::LottieError;
use vm::Vm;

mod art;
mod colour;
mod files;
mod header;
mod lexer;
mod object;
mod ops;
mod shading;
mod state;
#[cfg(test)]
mod tests;
mod vm;

const LETTER: [f64; 4] = [0.0, 0.0, 612.0, 792.0];
const DRAWN: f64 = 0.8;

pub fn is_eps(bytes: &[u8]) -> bool {
    header::postscript(bytes).is_some()
}

pub fn import_as(
    bytes: &[u8],
    source: &Path,
    layers: SvgLayers,
    carry_on: &mut dyn FnMut(f64) -> bool,
) -> Result<Imported, LottieError> {
    let drawing = drawing(bytes, source, &mut |k| carry_on(k * DRAWN))?;
    import_drawing(&drawing, source, layers, &mut |k| {
        carry_on(DRAWN + k * (1.0 - DRAWN))
    })
}

fn drawing(
    bytes: &[u8],
    source: &Path,
    carry_on: &mut dyn FnMut(f64) -> bool,
) -> Result<Drawing, LottieError> {
    let src = header::postscript(bytes).ok_or(LottieError::NotEps)?;
    let page = header::bounds(src);
    let mut vm = Vm::new(src, page.unwrap_or(LETTER), carry_on);
    vm.art.page = page;
    vm.draw()?;
    let page = page
        .or_else(|| vm.art.bounds().filter(|b| b[2] > b[0] && b[3] > b[1]))
        .unwrap_or(LETTER);
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    Ok(Drawing {
        text: vm.art.svg(page, &stem),
        left_out: vm.left_out.into_iter().collect(),
        approximated: vm.approximated.into_iter().collect(),
    })
}
