// The engine's noise, line for line (fx_noise_core.wgsl): the same integer
// hash, the same lattice and the same octave sum, so a field drawn here is the
// field the project was made with. Shared by every pass that reads it.

export const NOISE = `
uint nc_splitmix32(uint x) {
  x = x + 0x9e3779b9u;
  x = x ^ (x >> 16u);
  x = x * 0x21f0aaadu;
  x = x ^ (x >> 15u);
  x = x * 0x735a2d97u;
  x = x ^ (x >> 15u);
  return x;
}
uint nc_lattice_hash(uint seed, uint channel, int x, int y, int z) {
  uint h = seed;
  h = nc_splitmix32(h ^ channel);
  h = nc_splitmix32(h ^ uint(x));
  h = nc_splitmix32(h ^ uint(y));
  h = nc_splitmix32(h ^ uint(z));
  return h;
}
float nc_hash01(uint seed, uint channel, int x, int y, int z) {
  return float(nc_lattice_hash(seed, channel, x, y, z) >> 8u) / 16777216.0;
}
float nc_smooth3(float t) { return t * t * (3.0 - 2.0 * t); }
float nc_fade5(float t) { return t * t * t * (t * (t * 6.0 - 15.0) + 10.0); }
float nc_grad_dot(uint idx, float dx, float dy, float dz) {
  float s0 = (idx & 1u) != 0u ? -1.0 : 1.0;
  float s1 = (idx & 2u) != 0u ? -1.0 : 1.0;
  uint g = idx / 4u;
  if (g == 0u) return s0 * dx + s1 * dy;
  if (g == 1u) return s0 * dx + s1 * dz;
  return s0 * dy + s1 * dz;
}
float nc_value3(uint seed, uint ch, float x, float y, float z) {
  float xf = floor(x), yf = floor(y), zf = floor(z);
  int ix = int(xf), iy = int(yf), iz = int(zf);
  float u = nc_smooth3(x - xf), v = nc_smooth3(y - yf), w = nc_smooth3(z - zf);
  float x00 = mix(nc_hash01(seed, ch, ix, iy, iz), nc_hash01(seed, ch, ix + 1, iy, iz), u);
  float x10 = mix(nc_hash01(seed, ch, ix, iy + 1, iz), nc_hash01(seed, ch, ix + 1, iy + 1, iz), u);
  float x01 = mix(nc_hash01(seed, ch, ix, iy, iz + 1), nc_hash01(seed, ch, ix + 1, iy, iz + 1), u);
  float x11 = mix(nc_hash01(seed, ch, ix, iy + 1, iz + 1), nc_hash01(seed, ch, ix + 1, iy + 1, iz + 1), u);
  return mix(mix(x00, x10, v), mix(x01, x11, v), w) * 2.0 - 1.0;
}
float nc_corner(uint seed, uint ch, int ix, int iy, int zz, int dx, int dy, int dz, float fx, float fy, float fz) {
  uint idx = nc_lattice_hash(seed, ch, ix + dx, iy + dy, zz) % 12u;
  return nc_grad_dot(idx, fx - float(dx), fy - float(dy), fz - float(dz));
}
float nc_perlin3(uint seed, uint ch, float x, float y, float z) {
  float xf = floor(x), yf = floor(y), zf = floor(z);
  int ix = int(xf), iy = int(yf), iz = int(zf);
  float fx = x - xf, fy = y - yf, fz = z - zf;
  float u = nc_fade5(fx), v = nc_fade5(fy), w = nc_fade5(fz);
  int z0 = iz, z1 = iz + 1;
  float x00 = mix(nc_corner(seed, ch, ix, iy, z0, 0, 0, 0, fx, fy, fz), nc_corner(seed, ch, ix, iy, z0, 1, 0, 0, fx, fy, fz), u);
  float x10 = mix(nc_corner(seed, ch, ix, iy, z0, 0, 1, 0, fx, fy, fz), nc_corner(seed, ch, ix, iy, z0, 1, 1, 0, fx, fy, fz), u);
  float x01 = mix(nc_corner(seed, ch, ix, iy, z1, 0, 0, 1, fx, fy, fz), nc_corner(seed, ch, ix, iy, z1, 1, 0, 1, fx, fy, fz), u);
  float x11 = mix(nc_corner(seed, ch, ix, iy, z1, 0, 1, 1, fx, fy, fz), nc_corner(seed, ch, ix, iy, z1, 1, 1, 1, fx, fy, fz), u);
  return mix(mix(x00, x10, v), mix(x01, x11, v), w) * 1.1547005;
}
// Perlin when perlin is set, folded about zero when turbulent is set.
float nc_fractal(uint seed, int octaves, float gain, float lac, bool perlin, bool turbulent, float x, float y, float z) {
  float amp = 1.0, freq = 1.0, sum = 0.0, norm = 0.0;
  for (int o = 0; o < 10; o++) {
    if (o >= octaves) break;
    float n = perlin ? nc_perlin3(seed, uint(o), x * freq, y * freq, z) : nc_value3(seed, uint(o), x * freq, y * freq, z);
    if (turbulent) n = abs(n) * 2.0 - 1.0;
    sum += n * amp;
    norm += amp;
    amp *= gain;
    freq *= lac;
  }
  return sum / max(norm, 1e-6);
}
`;
