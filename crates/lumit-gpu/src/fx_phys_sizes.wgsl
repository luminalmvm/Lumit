struct PhysCuts {
    per: u32,
    count: u32,
    pad0: u32,
    pad1: u32,
};

const PHYS_ROW: u32 = 65535u;
const PHYS_LANES: u32 = 64u;
const PHYS_BLOCK: u32 = 256u;
const PHYS_USED: u32 = 1u;
const PHYS_COUNT: u32 = 3u;
const PHYS_ARG_SCAN: u32 = 0u;
const PHYS_ARG_PLACE: u32 = 1u;
const PHYS_ARG_KID_SCAN: u32 = 2u;
const PHYS_ARG_KIDS: u32 = 3u;
const PHYS_ARG_KID_PLACE: u32 = 4u;
const PHYS_ARG_CUTS: u32 = 5u;

@group(0) @binding(0) var<uniform> cuts: PhysCuts;
@group(0) @binding(1) var<storage, read> state: array<vec4<u32>>;
@group(0) @binding(2) var<storage, read> head: array<u32>;
@group(0) @binding(3) var<storage, read_write> args: array<u32>;

fn phys_size(slot: u32, rows: u32, each: u32) {
    let groups = (rows + each - 1u) / each;
    args[slot * 3u] = min(groups, PHYS_ROW);
    args[slot * 3u + 1u] = (groups + PHYS_ROW - 1u) / PHYS_ROW;
    args[slot * 3u + 2u] = 1u;
}

@compute @workgroup_size(1)
fn phys_size_first() {
    let rows = state[0].y;
    phys_size(PHYS_ARG_KID_SCAN, rows, PHYS_BLOCK);
    for (var k = 0u; k < cuts.count; k++) {
        let begin = min(rows, k * cuts.per);
        phys_size(PHYS_ARG_CUTS + k, min(rows - begin, cuts.per), PHYS_LANES);
    }
}

@compute @workgroup_size(1)
fn phys_size_kids() {
    phys_size(PHYS_ARG_KID_SCAN, head[PHYS_COUNT], PHYS_BLOCK);
    phys_size(PHYS_ARG_KIDS, head[PHYS_COUNT], PHYS_LANES);
    phys_size(PHYS_ARG_KID_PLACE, head[PHYS_USED], PHYS_LANES);
    phys_size(PHYS_ARG_SCAN, state[0].y, PHYS_BLOCK);
    phys_size(PHYS_ARG_PLACE, state[0].y, PHYS_LANES);
}
