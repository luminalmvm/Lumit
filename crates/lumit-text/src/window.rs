use lumit_core::mask::MaskPolyline;
use lumit_core::shape::ink::{Eight, Sixteen};
use lumit_core::text::GlyphXform;

use crate::{styled, RasterText, TextBlock};

impl RasterText {
    #[must_use]
    pub fn clear() -> Self {
        RasterText {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub scale: f64,
    pub corner: (f64, f64),
    pub size: (u32, u32),
}

#[must_use]
pub fn rasterise(
    block: &TextBlock<'_>,
    xforms: &[GlyphXform],
    along: Option<(&MaskPolyline, f32)>,
    grow: [u32; 4],
    window: &Window,
    deep: bool,
) -> Vec<u8> {
    #[allow(clippy::cast_precision_loss)]
    let fit = (along.is_none() && block.plain()).then(|| {
        let laid = crate::layout(block, !xforms.is_empty());
        let line = laid.lines.first();
        [
            line.and_then(|l| l.carets.first().copied())
                .unwrap_or(laid.left)
                + grow[0] as f32,
            line.map_or(0.0, |l| l.baseline) + grow[1] as f32,
        ]
    });
    let drawn = styled::window::Drawn {
        block,
        xforms,
        window,
    };
    if deep {
        drawn.rasterise::<Sixteen, 8>(along, fit, grow)
    } else {
        drawn.rasterise::<Eight, 4>(along, fit, grow)
    }
}
