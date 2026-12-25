const PHYS_LIMB: f32 = 4294967296.0;
const PHYS_LIMB_INV: f32 = 2.3283064e-10;
const PHYS_LIMB_MOST: f32 = 4.611686e18;

fn phys_limbs(x: f32) -> vec2<u32> {
    let a = min(abs(round(x)), PHYS_LIMB_MOST);
    let hi = floor(a * PHYS_LIMB_INV);
    let lo = u32(a - hi * PHYS_LIMB);
    let h = u32(hi);
    if (!(x < 0.0)) {
        return vec2<u32>(lo, h);
    }
    if (lo == 0u) {
        return vec2<u32>(0u, 0u - h);
    }
    return vec2<u32>(0u - lo, ~h);
}

fn phys_limbs_value(v: vec2<u32>) -> f32 {
    if (bitcast<i32>(v.y) >= 0) {
        return f32(v.y) * PHYS_LIMB + f32(v.x);
    }
    var hi = ~v.y;
    if (v.x == 0u) {
        hi = hi + 1u;
    }
    return -(f32(hi) * PHYS_LIMB + f32(0u - v.x));
}

fn phys_limb_add(at: u32, v: vec2<u32>) {
    if (v.x == 0u && v.y == 0u) {
        return;
    }
    var carry = 0u;
    if (v.x != 0u) {
        let old = atomicAdd(&phys_deposit[at], v.x);
        carry = select(0u, 1u, old + v.x < old);
    }
    if (v.y + carry != 0u) {
        atomicAdd(&phys_deposit[at + 1u], v.y + carry);
    }
}
