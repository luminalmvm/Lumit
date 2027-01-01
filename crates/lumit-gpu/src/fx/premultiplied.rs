use std::sync::Arc;

use crate::{ColourEngine, DisplayParams, GpuContext, OcioArtefact};

impl ColourEngine {
    pub fn linearise_premultiplied(
        &self,
        ctx: &GpuContext,
        src: &wgpu::Texture,
        ocio: Option<&OcioArtefact>,
        codes: bool,
    ) -> wgpu::Texture {
        let (layout, entry) = match ocio {
            Some(_) => (&self.ocio_pipeline_layout, "fs_ocio_alpha_in"),
            None if codes => (&self.pipeline_layout, "fs_decode_alpha_in"),
            None if crate::same_read::tabled(src) => (&self.pipeline_layout, "fs_table_alpha_in"),
            None => (&self.pipeline_layout, "fs_copy_alpha_in"),
        };
        let format = ctx.working();
        let key = (format, entry);
        let cached = self
            .premultiplied
            .lock()
            .ok()
            .and_then(|cache| cache.get(&key).cloned());
        let pipeline = cached.unwrap_or_else(|| {
            let pipeline = Arc::new(crate::colour::fullscreen_pipeline(
                &ctx.device,
                layout,
                &self.shader,
                format,
                entry,
                "vs_fullscreen",
                entry,
            ));
            if let Ok(mut cache) = self.premultiplied.lock() {
                cache.insert(key, pipeline.clone());
            }
            pipeline
        });
        self.pass(
            ctx,
            &pipeline,
            src,
            format,
            wgpu::TextureUsages::COPY_SRC,
            "linearise",
            DisplayParams::NEUTRAL,
            ocio,
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::fx::common::readback_linear_f32;
    use crate::fx::tests::worst_f16_ulp;

    #[test]
    fn one_step_makes_the_picture_two_steps_made() {
        let Some(ctx) = crate::test_support::lease() else {
            crate::no_adapter();
            return;
        };
        let (engine, fx) = (ctx.colour(), ctx.fx());
        let (w, h) = (64u32, 32u32);
        let code = |i: u32| (i % 4 == 3, (i * 37 + i / 256) % 256);
        for opaque in [true, false] {
            let bytes: Vec<u8> = (0..w * h * 4)
                .map(code)
                .map(|(alpha, v)| if alpha && opaque { 255 } else { v as u8 })
                .collect();
            let deep: Vec<u8> = bytes
                .iter()
                .flat_map(|v| (u16::from(*v) * 257).to_le_bytes())
                .collect();
            let shallow = engine.upload_srgb8(&ctx, &bytes, w, h);
            let sixteen = engine.upload_srgb16(&ctx, &deep, w, h);
            for (src, codes) in [(&shallow, false), (&sixteen, true)] {
                let linear = if codes {
                    engine.linearise_codes(&ctx, src, None)
                } else {
                    engine.linearise(&ctx, src)
                };
                let two = fx.premultiply(&ctx, &linear);
                let one = engine.linearise_premultiplied(&ctx, src, None, codes);
                let two = readback_linear_f32(&ctx, &two, w, h).unwrap();
                let one = readback_linear_f32(&ctx, &one, w, h).unwrap();
                assert!(one.iter().any(|v| *v > 0.5), "codes {codes}: it draws");
                let worst = worst_f16_ulp(&two, &one);
                assert!(
                    worst <= if opaque { 0 } else { 3 },
                    "opaque {opaque}, codes {codes}: {worst} ulp"
                );
            }
        }
    }
}
