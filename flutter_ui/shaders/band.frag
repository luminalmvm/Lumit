#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

uniform vec2 uSize;
uniform vec4 uMove;
uniform vec3 uGround;
uniform vec3 uInkA;
uniform vec3 uInkB;
uniform vec3 uInkC;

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
  float f = fract(at) * 3.0;
  float k = smoothstep(0.0, 1.0, fract(f));
  if (f < 1.0) return mix(uInkA, uInkB, k);
  if (f < 2.0) return mix(uInkB, uInkC, k);
  return mix(uInkC, uInkA, k);
}

void main() {
  vec2 p = FlutterFragCoord().xy;
  float time = uMove.x;
  float strength = uMove.y;
  float solid = uMove.z;
  float x = p.x / uSize.x;
  float front = uSize.y * (0.10 + 0.07 * sin(x * 5.2 + time * 0.50) +
      0.045 * sin(x * 9.1 - time * 0.33 + 1.7));
  float d = p.y - front;
  float lobes = 0.5 + 0.5 * sin(x * 7.0 + time * 0.4);
  float tail = uSize.y * mix(0.55, 1.0, lobes);
  float k = clamp(1.0 - d / tail, 0.0, 1.0);
  float below = k * k * k * (k * (6.0 * k - 15.0) + 10.0);
  float above = pow(1.0 - clamp(-d / 26.0, 0.0, 1.0), 2.3);
  float band = (d >= 0.0 ? below * below : above) * strength;
  band = mix(band, 1.0 - smoothstep(0.75, 1.75, abs(d)), solid);

  float flow = 0.58 + 0.34 * x + 0.035 * time + 0.0016 * d;
  vec3 lab = ring(flow);
  float u = (d + 2.0) / 9.0;
  lab = mix(lab, vec3(0.99, 0.0, 0.0), 0.55 * exp(-u * u) * (1.0 - solid));
  vec3 ink = screen(lab);
  float grain = fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
  ink += (grain - 0.5) / 255.0;
  fragColor = vec4(mix(uGround, ink, clamp(band, 0.0, 1.0)), 1.0);
}
