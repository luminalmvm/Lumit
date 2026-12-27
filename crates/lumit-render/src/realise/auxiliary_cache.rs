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

pub(super) struct Keys {
    pub(super) full: u128,
    first: Option<u128>,
}

fn digest(hash: &blake3::Hasher) -> u128 {
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize().as_bytes()[..16]);
    u128::from_le_bytes(bytes)
}

pub(super) fn key(
    stack: &ResolvedStack,
    raster: (u32, u32),
    premultiplied: bool,
    self_contained: bool,
) -> Option<Keys> {
    if !self_contained {
        return None;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(&raster.0.to_le_bytes());
    hash.update(&raster.1.to_le_bytes());
    hash.update(&[u8::from(premultiplied)]);
    stack.laid().feed(&mut |bytes| {
        hash.update(bytes);
    });
    let mut first = None;
    for (i, op) in stack.iter().enumerate() {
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
        if i == 0 && stack.len() > 1 && matches!(name, "blur" | "directional_blur" | "radial_blur")
        {
            first = Some(digest(&hash));
        }
    }
    Some(Keys {
        full: digest(&hash),
        first,
    })
}

pub(crate) struct Picture<'a> {
    flow: &'a std::cell::RefCell<super::CompositeFlow>,
    source: &'a wgpu::Texture,
    key: u128,
}

impl Picture<'_> {
    pub(crate) fn held(&self) -> Option<wgpu::Texture> {
        let mut state = self.flow.try_borrow_mut().ok()?;
        let held = &mut state.auxiliary_textures;
        let entry = held
            .entries
            .iter_mut()
            .find(|e| e.source == *self.source && e.key == self.key)?;
        entry.used = held.frame;
        Some(entry.picture.clone())
    }

    pub(crate) fn keep(&self, ctx: &lumit_gpu::GpuContext, result: &wgpu::Texture) -> bool {
        if ctx.vram_pressure().should_trim() || crate::cancel::requested() || result == self.source
        {
            return false;
        }
        let Ok(mut state) = self.flow.try_borrow_mut() else {
            return false;
        };
        let held = &mut state.auxiliary_textures;
        let bytes = lumit_gpu::texture_bytes(result.format(), result.width(), result.height());
        if held.bytes.saturating_add(bytes) > MAX_BYTES {
            return false;
        }
        let Some(room) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) else {
            return false;
        };
        held.bytes += bytes;
        held.entries.push(Kept {
            source: self.source.clone(),
            key: self.key,
            picture: result.clone(),
            room,
            used: held.frame,
        });
        true
    }
}

impl Realiser<'_> {
    pub(super) fn fold_auxiliary(
        &self,
        key: Option<Keys>,
        source: wgpu::Texture,
        make: impl FnOnce(wgpu::Texture, Option<&Picture<'_>>) -> wgpu::Texture,
    ) -> wgpu::Texture {
        let Some((flow, key)) = self.flow.zip(key) else {
            return make(source, None);
        };
        let picture = |key| Picture {
            flow,
            source: &source,
            key,
        };
        let output = picture(key.full);
        if let Some(held) = output.held() {
            return held;
        }
        let first = key.first.map(picture);
        let result = make(source.clone(), first.as_ref());
        output.keep(&self.ctx, &result);
        result
    }
}
