#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

uniform vec2 uSize;
uniform vec2 uOrigin;
uniform vec4 uFront;
uniform vec2 uLens;
uniform sampler2D uWas;

out vec4 fragColor;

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

void main() {
  vec2 p = FlutterFragCoord().xy;
  float time = uFront.y;
  vec2 raw = p - uOrigin;
  float reach = max(length(raw), 0.0001);
  vec2 away = raw / reach;
  float rough = 0.62 * noise(away * 2.4 + vec2(0.31, -0.23) * time) +
      0.38 * noise(away * 5.5 + p * 0.006 + vec2(-0.5, 0.4) * time);
  float d = reach - uFront.x;
  d += uFront.w * (2.0 * rough - 1.0) * smoothstep(0.0, 60.0, reach) *
      bell(d, 240.0);
  float lift = bell(d, uLens.y * (d > 0.0 ? 0.85 : 1.5));
  vec2 at = clamp(p - away * uFront.z * uLens.x * lift, vec2(0.5), uSize - 0.5);
  fragColor = texture(uWas, at / uSize);
}
