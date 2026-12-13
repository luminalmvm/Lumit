use super::Realiser;
use lumit_core::fx::builtins::{LFX_MATCH_PREFIX, OFX_MATCH_PREFIX};
use lumit_core::fx::effects::custom_shader;
use lumit_core::fx::params::ResolvedStack;

const MAX_BYTES: u64 = 192 * 1024 * 1024;

struct Kept {
    source: wgpu::Texture,
    key: u128,
    picture: wgpu::Texture,
    room: lumit_budget::Reservation,
    used: u64,
}

#[derive(Default)]
pub(super) struct AuxiliaryTextures {
    entries: Vec<Kept>,
    bytes: u64,
    frame: u64,
}

impl AuxiliaryTextures {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    pub(super) fn next_frame(&mut self) {
        self.frame += 1;
        self.entries.retain(|entry| entry.used + 1 >= self.frame);
        self.bytes = self.entries.iter().map(|entry| entry.room.bytes()).sum();
    }
}

pub(super) fn key(
    stack: &ResolvedStack,
    raster: (u32, u32),
    premultiplied: bool,
    self_contained: bool,
) -> Option<u128> {
    if !self_contained {
        return None;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(&raster.0.to_le_bytes());
    hash.update(&raster.1.to_le_bytes());
    hash.update(&[u8::from(premultiplied)]);
    for op in stack.iter() {
        let name = op.def.schema().match_name;
        if name.starts_with(OFX_MATCH_PREFIX) || name == "custom_shader" {
            return None;
        }
        hash.update(op.instance.as_bytes());
        if name.starts_with(LFX_MATCH_PREFIX) {
            let shader = lumit_core::fx::lfx::built(custom_shader::hash_in(op.params)?)?;
            if shader.is_off() {
                return None;
            }
            if shader.program.as_ref().ok()?.reads_time {
                hash.update(&op.lt.to_bits().to_le_bytes());
            }
        }
        op.feed_hash(&mut |bytes| {
            hash.update(bytes);
        });
    }
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize().as_bytes()[..16]);
    Some(u128::from_le_bytes(bytes))
}

impl Realiser<'_> {
    pub(super) fn fold_auxiliary(
        &self,
        key: Option<u128>,
        source: wgpu::Texture,
        make: impl FnOnce(wgpu::Texture) -> wgpu::Texture,
    ) -> wgpu::Texture {
        let Some((flow, key)) = self.flow.zip(key).filter(|_| self.profiler.is_none()) else {
            return make(source);
        };
        if let Ok(mut state) = flow.try_borrow_mut() {
            let held = &mut state.auxiliary_textures;
            if let Some(entry) = held
                .entries
                .iter_mut()
                .find(|entry| entry.source == source && entry.key == key)
            {
                entry.used = held.frame;
                return entry.picture.clone();
            }
        }
        let result = make(source.clone());
        if self.ctx.vram_pressure().should_trim() || crate::cancel::requested() {
            return result;
        }
        if let Ok(mut state) = flow.try_borrow_mut() {
            let held = &mut state.auxiliary_textures;
            let bytes = lumit_gpu::texture_bytes(result.format(), result.width(), result.height());
            if held.bytes.saturating_add(bytes) <= MAX_BYTES {
                if let Some(room) = self
                    .ctx
                    .ledger()
                    .try_reserve(lumit_budget::Tier::Vram, bytes)
                {
                    held.bytes += bytes;
                    held.entries.push(Kept {
                        source,
                        key,
                        picture: result.clone(),
                        room,
                        used: held.frame,
                    });
                }
            }
        }
        result
    }
}
