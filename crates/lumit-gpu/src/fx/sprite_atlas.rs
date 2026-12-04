use crate::GpuContext;

use super::points_draw::{DrawPoint, FieldTest, PointsDrawOp, SpriteFit};
use super::FxEngine;

const MOST: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteFrames {
    pub time: u32,
    pub count: u32,
    pub cols: u32,
    pub rate: f32,
}

impl Default for SpriteFrames {
    fn default() -> Self {
        Self {
            time: 0,
            count: 1,
            cols: 1,
            rate: 0.0,
        }
    }
}

impl SpriteFrames {
    #[must_use]
    pub fn cols(self) -> u32 {
        self.cols.max(1)
    }

    #[must_use]
    pub fn rows(self) -> u32 {
        self.count.div_ceil(self.cols()).max(1)
    }
}

impl FxEngine {
    pub fn sprite_atlas(
        &self,
        ctx: &GpuContext,
        pictures: &[&wgpu::Texture],
    ) -> Option<(wgpu::Texture, u32)> {
        let count = u32::try_from(pictures.len()).ok().filter(|n| *n > 1)?;
        let cols = (f64::from(count).sqrt().ceil() as u32).max(1);
        let rows = count.div_ceil(cols);
        let most = f64::from(ctx.device.limits().max_texture_dimension_2d.min(MOST));
        let (w, h) = pictures
            .iter()
            .fold((1, 1), |(w, h), p| (w.max(p.width()), h.max(p.height())));
        let k = (most / (f64::from(w) * f64::from(cols)))
            .min(most / (f64::from(h) * f64::from(rows)))
            .min(1.0);
        let cw = ((f64::from(w) * k).floor() as u32).max(1);
        let ch = ((f64::from(h) * k).floor() as u32).max(1);
        let (aw, ah) = (cw * cols, ch * rows);
        let stamps: Vec<DrawPoint> = (0..count)
            .map(|i| {
                let at = [
                    ((i % cols) as f32 + 0.5) * cw as f32,
                    ((i / cols) as f32 + 0.5) * ch as f32,
                    0.0,
                ];
                DrawPoint {
                    position: at,
                    size: cw as f32,
                    rotation: 0.0,
                    colour: [1.0; 4],
                    id: 0,
                    tail: at,
                    stretch: [1.0; 2],
                    age: 0.0,
                    life: 0.0,
                }
            })
            .collect();
        let fit = SpriteFit {
            unit: [1.0, ch as f32 / cw as f32],
            ..Default::default()
        };
        let runs: Vec<(PointsDrawOp<'_>, SpriteFit)> = stamps
            .iter()
            .zip(pictures)
            .map(|(stamp, picture)| {
                (
                    PointsDrawOp {
                        points: std::slice::from_ref(stamp),
                        feather: 0.0,
                        mix: 1.0,
                        projection: None,
                        field: FieldTest::None,
                        seed: 0,
                        mode: 1,
                        sprite: Some(picture),
                    },
                    fit,
                )
            })
            .collect();
        let clear = self.particulate_clear(ctx, aw, ah);
        let atlas = self.points_draw_runs(ctx, &clear, aw, ah, &runs);
        ctx.recycle(clear);
        Some((atlas, cols))
    }
}
