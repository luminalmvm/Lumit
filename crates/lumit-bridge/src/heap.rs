use std::alloc::{GlobalAlloc, Layout, System};

use mimalloc::MiMalloc;

const BIG: usize = 512 * 1024;

struct Heap;

#[global_allocator]
static HEAP: Heap = Heap;

fn small(size: usize) -> bool {
    size < BIG
}

// SAFETY: a block always goes back to the allocator its size came from, since every call is given the size it was made with.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if small(layout.size()) {
            MiMalloc.alloc(layout)
        } else {
            System.alloc(layout)
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if small(layout.size()) {
            MiMalloc.alloc_zeroed(layout)
        } else {
            System.alloc_zeroed(layout)
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if small(layout.size()) {
            MiMalloc.dealloc(block, layout);
        } else {
            System.dealloc(block, layout);
        }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        match (small(layout.size()), small(size)) {
            (true, true) => MiMalloc.realloc(block, layout, size),
            (false, false) => System.realloc(block, layout, size),
            _ => {
                let moved = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
                if !moved.is_null() {
                    std::ptr::copy_nonoverlapping(block, moved, layout.size().min(size));
                    self.dealloc(block, layout);
                }
                moved
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BIG;

    #[test]
    fn a_block_keeps_its_bytes_as_it_grows_and_shrinks_past_the_limit() {
        let mut block: Vec<u8> = (0..=255).cycle().take(BIG - 100).collect();
        let first = block.clone();
        block.reserve_exact(BIG);
        assert!(block == first);
        block.extend_from_within(..1000);
        assert!(block[..first.len()] == first[..]);
        block.truncate(5000);
        block.shrink_to_fit();
        assert!(block[..] == first[..5000]);
        assert!(vec![0u8; BIG + 1].iter().all(|b| *b == 0));
        assert!(vec![0u8; BIG - 1].iter().all(|b| *b == 0));
    }
}
