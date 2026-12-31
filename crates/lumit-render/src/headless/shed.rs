use super::HeadlessRenderer;

impl HeadlessRenderer {
    #[must_use]
    pub fn ledger(&self) -> &std::sync::Arc<lumit_budget::Ledger> {
        self.gpu.ledger()
    }

    #[must_use]
    pub fn card(&self) -> std::sync::Weak<std::sync::atomic::AtomicU64> {
        self.gpu.card()
    }

    pub fn shed_vram(&mut self, bytes: u64) -> u64 {
        let before = self.ledger().used(lumit_budget::Tier::Vram);
        let freed = |renderer: &Self| {
            before.saturating_sub(renderer.ledger().used(lumit_budget::Tier::Vram))
        };
        self.spare_readback = None;
        self.upload_pool.clear();
        self.release_preview_buffers();
        let want = usize::try_from(bytes.saturating_sub(freed(self))).unwrap_or(usize::MAX);
        if self.frame_textures.shed(want) > 0 {
            self.frame_texture_version += 1;
            self.shed_evictions();
        }
        if freed(self) < bytes {
            if let Some(parts) = self.parts.as_ref() {
                parts.flow.borrow_mut().let_go_of_pictures();
                if freed(self) < bytes {
                    parts.fx_cache.borrow_mut().trim_under_pressure();
                }
                for fx in parts.fx_all() {
                    fx.drop_kept_flares();
                }
                parts.flow.borrow_mut().let_go_of_flow();
                parts.compositor.drop_attachment(&self.gpu);
                parts.colour.drop_pack_room();
            }
            self.pool.let_go_of_flow();
            let need = self
                .ledger()
                .free(lumit_budget::Tier::Vram)
                .saturating_add(bytes.saturating_sub(freed(self)));
            crate::sim::room::free_up(
                &self.gpu,
                need.min(self.ledger().budget(lumit_budget::Tier::Vram)),
            );
            if freed(self) < bytes {
                crate::decode::on_card::card_short();
            }
        }
        freed(self)
    }

    #[must_use]
    pub fn frame_texture_fits(&self, bytes: usize) -> bool {
        self.preview_slots
            .is_none_or(|slots| self.frame_textures.len() < slots)
            && self.frame_textures.takes_without_evicting(bytes)
    }

    pub fn given_way(&self) -> u64 {
        self.gpu.given_way()
    }

    #[must_use]
    pub fn frame_excess(&self) -> u64 {
        self.gpu.frame_excess()
    }

    pub fn shed_ram(&mut self) -> u64 {
        let before = self.pool.memory().0;
        self.pool.trim_under_pressure();
        before.saturating_sub(self.pool.memory().0) as u64
    }
}
