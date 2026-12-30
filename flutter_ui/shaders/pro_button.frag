#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

uniform vec2 uSize;
uniform vec4 uShape;
uniform vec4 uLights;
uniform vec4 uTouch;
uniform vec3 uPulse;
uniform vec3 uState;
uniform vec3 uFace;
uniform vec3 uJade;
uniform vec3 uBlue;
uniform vec3 uDeep;

out vec4 fragColor;

float box(vec2 p, vec2 h, float r) {
  vec2 q = abs(p) - h + r;
  return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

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

float fall(vec2 v, float reach) {
  float q = dot(v, v) / (reach * reach);
  return 1.0 / ((1.0 + q) * (1.0 + q));
}

float hem(vec4 gap, float deep) {
  vec4 g = 1.0 - exp(-gap / deep);
  return 1.0 - g.x * g.y * g.z * g.w;
}

void main() {
  float radius = uShape.x;
  float margin = uShape.y;
  float pixel = uShape.z;
  float filled = uShape.w;
  float wake = uTouch.z;
  float come = uTouch.w;
  float time = uState.x;
  float air = uState.y;
  float dark = uState.z;

  vec2 h = uSize * 0.5;
  vec2 p = FlutterFragCoord().xy - h;
  float d = box(p, h, radius);
  float inside = clamp(0.5 - d / pixel, 0.0, 1.0);
  float rim = clamp(0.5 + (0.5 - abs(d + 0.5)) / pixel, 0.0, 1.0);
  float up = -p.y / h.y;

  float grain = fract(52.9829189 *
      fract(dot(FlutterFragCoord().xy / pixel, vec2(0.06711056, 0.00583715)))) - 0.5;
  if (filled > 1.5) {
    float q = uPulse.z;
    float r = length(p - uPulse.xy) - q * length(uSize) * 1.05;
    float wide = 30.0 + 90.0 * q;
    float wash = exp(-r * r / (wide * wide)) * pow(1.0 - q, 1.2);
    vec3 ink = mix(uJade, uBlue, smoothstep(-h.x, h.x, p.x + r * 0.6));
    ink = mix(ink, vec3(0.99, 0.0, 0.0), wash * 0.35 * dark);
    float alpha = clamp(wash * 0.34 + rim * wash * 0.6, 0.0, 1.0) * inside;
    alpha = clamp(alpha + grain / 255.0 * step(0.002, alpha), 0.0, 1.0);
    fragColor = vec4(screen(ink) * alpha, alpha);
    return;
  }

  float reach = mix(0.30, 0.26, wake) * uSize.x + 12.0;
  float a = fall(p - uLights.xy, reach);
  float b = fall(p - uLights.zw, reach);
  float ring = 0.0;
  if (uPulse.z >= 0.0) {
    float r = length(p - uPulse.xy) - uPulse.z * uSize.x * 1.05;
    float wide = 9.0 + 26.0 * uPulse.z;
    ring = exp(-r * r / (wide * wide)) * pow(1.0 - uPulse.z, 1.4);
  }
  float lit = min((a + b) * come + ring, 1.25);
  float jade = a * a * a + 0.002;
  float blue = b * b * b + 0.002;
  vec3 ink = (uJade * jade + uBlue * blue) / (jade + blue);
  ink = mix(uDeep, ink, smoothstep(0.0, 0.5, a * 1.6 + b + ring * 2.0));
  vec2 to = p - uTouch.xy;
  float spread = mix(52.0, 78.0, filled);
  float pool = exp(-dot(to, to) / (2.0 * spread * spread)) * wake;
  vec3 white = vec3(0.985, -0.012, 0.006);

  vec3 lab;
  vec3 haloInk;
  float halo;
  if (filled < 0.5) {
    vec4 gap = max(vec4(h.x - p.x, h.x + p.x, h.y - p.y, h.y + p.y), 0.0);
    float glow = ((hem(gap, 4.5) * 0.24 + hem(gap, 11.0) * 0.075) * lit +
        pool * 0.055 + ring * 0.09) * air;
    lab = mix(uFace + vec3(0.012 * up, 0.0, 0.0), ink, clamp(glow, 0.0, 0.7));
    vec3 edge = uFace + vec3(mix(-0.10, 0.12, dark), 0.0, 0.0);
    vec3 line = ink - vec3(0.14 * (1.0 - dark), 0.0, 0.0);
    edge = mix(edge, line, clamp(0.10 + lit * 1.15, 0.0, 1.0));
    float hot = 0.60 * smoothstep(0.5, 1.15, lit) * (0.6 + 0.4 * wake) +
        ring * 0.5;
    edge = mix(edge, white, clamp(hot, 0.0, 0.85) * dark);
    lab = mix(lab, edge, rim);
    float out_ = max(d, 0.0);
    halo = (exp(-out_ / 5.0) * 0.10 + exp(-out_ / 17.0) * 0.075) * lit *
        (0.8 + 0.3 * wake);
    haloInk = ink;
  } else {
    float x = p.x / h.x;
    float k = 0.5 + 0.40 * x + 0.10 * sin(up * 1.3 + x * 2.1 + time * 0.42) +
        0.05 * sin(x * 4.3 - time * 0.31);
    vec3 body = mix(uJade, uBlue, smoothstep(0.0, 1.0, k));
    lab = body;
    lab.x += 0.030 * up;
    lab = mix(lab, white, clamp(pool * 0.20 + ring * 0.34, 0.0, 0.7));
    lab = mix(lab, white, rim * 0.55 * smoothstep(-0.1, 1.0, up));
    lab.x -= rim * 0.10 * smoothstep(0.1, 1.0, -up);
    float low = max(box(p - vec2(0.0, 4.0), h - 2.0, max(radius - 2.0, 0.0)), 0.0);
    halo = (exp(-low / 7.0) * 0.20 + exp(-low / 18.0) * 0.12) *
        (0.7 + 0.55 * wake) * come;
    haloInk = body - vec3(0.12, 0.0, 0.0);
  }
  halo *= (1.0 - smoothstep(margin * 0.45, margin, d)) * air;

  vec3 colour = mix(screen(haloInk) * halo, screen(lab), inside);
  float alpha = mix(halo, 1.0, inside);
  alpha = clamp(alpha + grain / 255.0 * (1.0 - inside), 0.0, 1.0);
  fragColor = vec4(clamp(colour + grain / 255.0, 0.0, alpha), alpha);
}
