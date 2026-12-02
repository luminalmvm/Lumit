#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

uniform vec2 uSize;
uniform vec2 uOrigin;
uniform vec2 uLean;
uniform vec4 uFront;
uniform vec4 uMove;
uniform vec4 uLens;
uniform vec4 uBand;
uniform vec4 uRim;
uniform vec4 uShape;
uniform vec4 uHole;
uniform vec3 uInkA;
uniform vec3 uInkB;
uniform vec3 uInkC;
uniform vec3 uInkD;
uniform vec3 uInkE;
uniform vec3 uAhead;
uniform vec3 uBehind;
uniform sampler2D uWas;
uniform sampler2D uSoft;
uniform sampler2D uNow;
uniform sampler2D uNowSoft;

out vec4 fragColor;

vec3 screen(vec3 lab) {
  float l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
  float m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
  float s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
  l = l * l * l;
  m = m * m * m;
  s = s * s * s;
  vec3 lin = vec3(
      4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s);
  lin = clamp(lin, 0.0, 1.0);
  return mix(lin * 12.92, 1.055 * pow(lin, vec3(1.0 / 2.4)) - 0.055,
      step(0.0031308, lin));
}

vec3 ring(float at) {
  float f = fract(at) * 5.0;
  float k = smoothstep(0.2, 0.8, fract(f));
  if (f < 1.0) return mix(uInkA, uInkB, k);
  if (f < 2.0) return mix(uInkB, uInkC, k);
  if (f < 3.0) return mix(uInkC, uInkD, k);
  if (f < 4.0) return mix(uInkD, uInkE, k);
  return mix(uInkE, uInkA, k);
}

float bell(float x, float width) {
  float u = x / width;
  return exp(-u * u);
}

float hash(vec2 p) {
  return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float noise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x),
      mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

float fromFront(vec2 q, float spine, float radius, float squash, out float g,
    out vec2 away) {
  float mx = q.x * squash;
  vec2 v = vec2(max(abs(mx) - spine, 0.0), q.y);
  float l = max(length(v), 0.0001);
  vec2 slope = vec2(squash * v.x * sign(mx), v.y) / l;
  g = max(length(slope), 0.0001);
  away = slope / g;
  return (l - radius) / g;
}

void main() {
  vec2 p = FlutterFragCoord().xy;
  float time = uMove.x;
  float energy = uMove.y;
  float pull = uMove.z;
  float launched = uMove.w;
  float drop = uFront.w;

  vec2 raw = p - uOrigin;
  vec2 q = vec2(raw.x * uLean.x + raw.y * uLean.y,
      -raw.x * uLean.y + raw.y * uLean.x);
  float g;
  vec2 awayQ;
  float d = fromFront(q, uFront.x, uFront.y, uFront.z, g, awayQ);
  vec2 away = vec2(awayQ.x * uLean.x - awayQ.y * uLean.y,
      awayQ.x * uLean.y + awayQ.y * uLean.x);
  float reach = max(length(q), 0.0001);
  vec2 turn = q / reach;
  float angle = atan(turn.y, turn.x);
  float rough = 0.62 * noise(turn * 2.4 + vec2(0.31, -0.23) * time) +
      0.38 * noise(turn * 5.5 + p * 0.006 + vec2(-0.5, 0.4) * time);
  d += (uLens.w * (0.62 * sin(2.0 * angle + 1.1 * time) +
            0.38 * sin(3.0 * angle - 1.5 * time + 1.7)) +
          uShape.y * (2.0 * rough - 1.0)) *
      smoothstep(0.0, 60.0, reach) * bell(d, 240.0);

  float lift = bell(d, uLens.y * (d > 0.0 ? 0.85 : 1.5));
  vec2 swollen = away * energy * uLens.x * lift;
  float far = max(length(raw), 0.0001);
  vec2 out_ = raw / far;
  float near = smoothstep(0.0, 60.0, far);
  vec2 at = p - swollen + out_ * pull * exp(-far / 900.0) * near;
  vec2 split = (swollen - 0.5 * out_ * pull * exp(-far / 240.0) * near) * uLens.z;

  vec4 was;
  if (dot(split, split) < 0.0625) {
    was = texture(uWas, at / uSize);
  } else {
    vec2 s = split / uSize;
    vec2 c = at / uSize;
    vec4 a = texture(uWas, c - s);
    vec4 b = texture(uWas, c - 0.5 * s);
    vec4 m = texture(uWas, c);
    vec4 e = texture(uWas, c + 0.5 * s);
    vec4 f = texture(uWas, c + s);
    was.rgb = a.rgb * vec3(0.571, 0.0, 0.0) +
        b.rgb * vec3(0.343, 0.206, 0.0) +
        m.rgb * vec3(0.086, 0.588, 0.086) +
        e.rgb * vec3(0.0, 0.206, 0.343) +
        f.rgb * vec3(0.0, 0.0, 0.571);
    was.a = m.a;
  }
  float haze = energy * bell(d, d > 0.0 ? uRim.w * 0.375 : uRim.w);
  float soft = smoothstep(0.0, 0.8, haze);
  was = mix(was, texture(uSoft, at / uSize), soft);
  vec4 now = mix(texture(uNow, at / uSize), texture(uNowSoft, at / uSize), soft);

  float cover = mix(1.0, smoothstep(-48.0, 48.0, d), launched);
  vec4 colour = mix(mix(now, was, cover),
      was * clamp(max(length(swollen) * 1.5, haze * 2.5), 0.0, 1.0), drop) *
      uShape.w;

  float glow = uBand.z;
  float solid = uBand.w;
  float wide = smoothstep(40.0, 260.0, reach);
  float lobes = mix(0.5, 0.5 + 0.5 * sin(3.0 * angle + 0.9 * time), wide);
  float k = clamp(1.0 - d / uBand.x, 0.0, 1.0);
  float ahead = k * k * k * (k * (6.0 * k - 15.0) + 10.0);
  float behind = pow(
      1.0 - clamp(-d / (uBand.y * mix(0.6, 1.3, lobes)), 0.0, 1.0), 2.3);
  float band = (d >= 0.0 ? ahead : behind) * glow;
  band = mix(band, (1.0 - smoothstep(0.75, 1.75, abs(d))) * step(0.001, glow),
      solid);

  float flow = 0.62 + (0.16 * turn.x + 0.10 * turn.y + 0.25 * rough) * wide +
      0.13 * time + 0.0015 * d + 0.05 * sin(0.009 * q.y + time);
  vec3 lab = ring(flow);
  lab = mix(lab, uAhead, 0.5 * bell(d - 0.2 * uBand.x, 0.33 * uBand.x));
  lab = mix(lab, uBehind, 0.7 * (1.0 - smoothstep(-0.6 * uBand.y, -0.1 * uBand.y, d)));
  lab.yz *= 1.2;
  lab = mix(lab, vec3(0.99, 0.0, 0.0),
      0.6 * bell(d + 6.0, 0.18 * uBand.x) * (1.0 - solid));
  vec3 ink = screen(lab);
  float grain = fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
  ink += (grain - 0.5) / 255.0;
  colour = mix(colour * (1.0 - band) + vec4(ink, 1.0) * band,
      colour + vec4(ink * band * (1.0 - colour.rgb), 0.0), drop);

  vec2 half_ = uSize * 0.5;
  float corner = min(uShape.x, min(half_.x, half_.y));
  vec2 box = abs(p - half_) - (half_ - corner);
  float inset = corner - length(max(box, 0.0)) - min(max(box.x, box.y), 0.0);
  float round_ = atan(p.y - half_.y, p.x - half_.x);
  vec2 rounding = vec2(cos(round_), sin(round_));
  float lump = noise(rounding * 2.2 + vec2(0.23, 0.17) * time);
  float thick = 0.1 + 3.4 * lump * lump * lump;
  float hug = bell(inset, uRim.y * thick);
  float g2;
  vec2 away2;
  float d2 = fromFront(q, 0.0, uRim.z, uFront.z, g2, away2);
  float passed = smoothstep(0.0, 90.0, -d) * launched;
  float pulse = 0.5 + 0.5 * sin(3.4 * time - 2.0 * round_);
  float rim = hug * uRim.x * passed * smoothstep(-70.0, 70.0, d2) *
      (0.7 + 0.3 * pulse) * (1.0 - solid);
  vec3 rimLab = ring(0.5 * round_ / 3.14159 + 0.05 * time + 0.15 * lump);
  rimLab.yz *= 1.35;
  vec3 rimInk = screen(rimLab);
  float hair = bell(inset - 0.75, 0.9) * uShape.z * passed *
      smoothstep(-70.0, 70.0, d2 + 140.0) * (1.0 - solid);
  rimInk = mix(rimInk, vec3(1.0), 0.6 * pulse * hair / max(rim + hair, 0.001));
  rim = clamp(rim + hair, 0.0, 1.0);
  colour = mix(colour * (1.0 - rim) + vec4(rimInk, 1.0) * rim,
      colour + vec4(rimInk * rim * (1.0 - colour.rgb), 0.0), drop);

  float hr = min(6.0, uHole.w);
  vec2 hb = abs(p - uHole.xy) - uHole.zw + hr;
  float hd = length(max(hb, 0.0)) + min(max(hb.x, hb.y), 0.0) - hr;
  fragColor = colour * smoothstep(-0.5, 0.5, hd);
}
