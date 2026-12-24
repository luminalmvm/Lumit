use super::HeadlessRenderer;

impl HeadlessRenderer {
    #[must_use]
    pub fn ledger(&self) -> &std::sync::Arc<lumit_budget::Ledger> {
        self.gpu.ledger()
    }

    pub fn shed_vram(&mut self, bytes: u64) -> u64 {
        let want = usize::try_from(bytes).unwrap_or(usize::MAX);
        let gone = self.frame_textures.shed(want);
        if gone > 0 {
            self.frame_texture_version += 1;
            self.demote_evicted(true);
        }
        if gone < want {
            let held = self.ledger().held(lumit_budget::Tier::Vram);
            if let Some(parts) = self.parts.as_ref() {
                parts.flow.borrow_mut().let_go_of_pictures();
                let freed = held.saturating_sub(self.ledger().held(lumit_budget::Tier::Vram));
                if (gone as u64).saturating_add(freed) < bytes {
                    parts.fx_cache.borrow_mut().trim_under_pressure();
                }
                for fx in parts.fx_all() {
                    fx.drop_kept_flares();
                }
                parts.flow.borrow_mut().let_go_of_flow();
                parts.compositor.drop_attachment();
                parts.colour.drop_pack_room();
            }
            self.pool.let_go_of_flow();
            self.upload_pool.clear();
            let freed = held.saturating_sub(self.ledger().held(lumit_budget::Tier::Vram));
            let more = bytes.saturating_sub((gone as u64).saturating_add(freed));
            let free = self.ledger().free(lumit_budget::Tier::Vram);
            let need = free.saturating_add(more);
            let most = self.ledger().budget(lumit_budget::Tier::Vram);
            crate::sim::room::free_up(&self.gpu, need.min(most));
            let freed = held.saturating_sub(self.ledger().held(lumit_budget::Tier::Vram));
            if (gone as u64).saturating_add(freed) < bytes {
                crate::decode::on_card::card_short();
            }
        }
        gone as u64
    }

    #[must_use]
    pub fn frame_texture_fits(&self, bytes: usize) -> bool {
        self.frame_textures.takes_without_evicting(bytes)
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
