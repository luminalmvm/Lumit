// The small layer over WebGL2 the Stella renderer is written against: half
// float pictures with their framebuffers, a pool so a frame allocates nothing
// once it is warm, and one call that runs a fragment shader over a picture.

export interface Tex {
  tex: WebGLTexture;
  fbo: WebGLFramebuffer;
  w: number;
  h: number;
}

type Uniform = number | number[] | Float32Array | Tex | null;

// Shared by every shader: the helpers the engine's kernels lean on, written
// once so no two passes disagree about a half texel.
const PRELUDE = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
out vec4 o;
ivec2 size_of(sampler2D s) { return textureSize(s, 0); }
vec4 load(sampler2D s, ivec2 p) { ivec2 n = textureSize(s, 0); return texelFetch(s, clamp(p, ivec2(0), n - 1), 0); }
vec4 load_or_clear(sampler2D s, ivec2 p) {
  ivec2 n = textureSize(s, 0);
  bool inside = p.x >= 0 && p.y >= 0 && p.x < n.x && p.y < n.y;
  return inside ? texelFetch(s, clamp(p, ivec2(0), n - 1), 0) : vec4(0.0);
}
// Bilinear at a position in pixels, pixel centres at .5, edges held.
vec4 bilinear(sampler2D s, vec2 q) {
  vec2 f = q - 0.5; vec2 b = floor(f); vec2 t = f - b; ivec2 i = ivec2(b);
  vec4 c00 = load(s, i), c10 = load(s, i + ivec2(1, 0)), c01 = load(s, i + ivec2(0, 1)), c11 = load(s, i + ivec2(1, 1));
  return mix(mix(c00, c10, t.x), mix(c01, c11, t.x), t.y);
}
// The same with everything outside the picture clear.
vec4 bilinear_clear(sampler2D s, vec2 q) {
  vec2 f = q - 0.5; vec2 b = floor(f); vec2 t = f - b; ivec2 i = ivec2(b);
  vec4 c00 = load_or_clear(s, i), c10 = load_or_clear(s, i + ivec2(1, 0)), c01 = load_or_clear(s, i + ivec2(0, 1)), c11 = load_or_clear(s, i + ivec2(1, 1));
  return mix(mix(c00, c10, t.x), mix(c01, c11, t.x), t.y);
}
vec3 unpremult(vec4 c) { return c.a > 0.0 ? c.rgb / c.a : vec3(0.0); }
const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
`;

const VERT = `#version 300 es
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

export interface Program {
  prog: WebGLProgram;
  loc: Map<string, WebGLUniformLocation | null>;
  types: Map<string, number>;
  // Checked and its uniforms read. Until then it may still be compiling.
  done: boolean;
  fs: WebGLShader;
  src: string;
}

export class GL {
  gl: WebGL2RenderingContext;
  private pool: Tex[] = [];
  private vao: WebGLVertexArrayObject;
  private vert: WebGLShader;
  private programs = new Map<string, Program>();
  // Pictures handed out this frame, returned to the pool at its end.
  private lent = new Set<Tex>();
  // Where the browser can say whether a program has finished compiling
  // without waiting for it (KHR_parallel_shader_compile).
  private parallel: { COMPLETION_STATUS_KHR: number } | null;
  // A dry frame draws nothing and allocates nothing. It only starts the
  // programs it would use compiling, so they all compile at once.
  dry = false;

  constructor(gl: WebGL2RenderingContext) {
    this.gl = gl;
    if (!gl.getExtension("EXT_color_buffer_float")) throw new Error("no float targets");
    gl.getExtension("OES_texture_float_linear");
    this.parallel = gl.getExtension("KHR_parallel_shader_compile");
    this.vao = gl.createVertexArray()!;
    this.vert = this.shader(gl.VERTEX_SHADER, VERT);
  }

  // Compiled without asking how it went, because asking waits for the
  // compiler. A failure shows when the program it is in is first used.
  private shader(type: number, src: string) {
    const gl = this.gl;
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    return s;
  }

  // A fragment shader, compiled once and kept by its source. With `vert`, the
  // source is a whole shader with its own vertex shader and no prelude. It is
  // linked at once and checked, with its uniforms read, when first used.
  program(body: string, vert?: string): Program {
    let p = this.programs.get(body);
    if (!p) {
      const gl = this.gl;
      const src = vert ? body : PRELUDE + body;
      const fs = this.shader(gl.FRAGMENT_SHADER, src);
      const prog = gl.createProgram()!;
      gl.attachShader(prog, vert ? this.shader(gl.VERTEX_SHADER, vert) : this.vert);
      gl.attachShader(prog, fs);
      gl.linkProgram(prog);
      p = { prog, loc: new Map(), types: new Map(), done: false, fs, src };
      this.programs.set(body, p);
    }
    if (!p.done && !this.dry) this.finish(p);
    return p;
  }

  private finish(p: Program) {
    const gl = this.gl;
    const prog = p.prog;
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      const log = gl.getShaderInfoLog(p.fs) || gl.getProgramInfoLog(prog);
      const lines = p.src.split("\n").map((l, i) => `${i + 1}: ${l}`).join("\n");
      throw new Error(`shader: ${log}\n${lines}`);
    }
    const n = gl.getProgramParameter(prog, gl.ACTIVE_UNIFORMS) as number;
    for (let i = 0; i < n; i++) {
      const info = gl.getActiveUniform(prog, i)!;
      const name = info.name.replace(/\[0\]$/, "");
      p.loc.set(name, gl.getUniformLocation(prog, info.name));
      p.types.set(name, info.type);
    }
    p.done = true;
  }

  // True once every program started has finished compiling. Where the
  // browser cannot say without waiting, true at once, and first use waits.
  ready(): boolean {
    const par = this.parallel;
    if (!par) return true;
    for (const p of this.programs.values()) {
      if (!p.done && !this.gl.getProgramParameter(p.prog, par.COMPLETION_STATUS_KHR)) return false;
    }
    return true;
  }

  // A picture with nothing behind it, for a dry frame.
  private none(w: number, h: number): Tex {
    return { tex: null!, fbo: null!, w, h };
  }

  // A picture of this size from the pool, cleared or not.
  take(w: number, h: number, clear = true): Tex {
    w = Math.max(1, Math.round(w));
    h = Math.max(1, Math.round(h));
    if (this.dry) return this.none(w, h);
    const gl = this.gl;
    let t = this.pool.findIndex((x) => x.w === w && x.h === h);
    let out: Tex;
    if (t >= 0) {
      out = this.pool.splice(t, 1)[0];
    } else {
      const tex = gl.createTexture()!;
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, w, h);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      const fbo = gl.createFramebuffer()!;
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
      out = { tex, fbo, w, h };
    }
    this.lent.add(out);
    if (clear) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, out.fbo);
      gl.viewport(0, 0, w, h);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
    }
    return out;
  }

  // A two-channel picture that lives outside the pool, for caches: 8-bit,
  // or 32-bit float for coordinates.
  keep(w: number, h: number, float = false): Tex {
    if (this.dry) return this.none(w, h);
    const gl = this.gl;
    const tex = gl.createTexture()!;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texStorage2D(gl.TEXTURE_2D, 1, float ? gl.RG32F : gl.RG8, w, h);
    const filter = float ? gl.NEAREST : gl.LINEAR;
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    const fbo = gl.createFramebuffer()!;
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    return { tex, fbo, w, h };
  }

  drop(t: Tex) {
    this.gl.deleteTexture(t.tex);
    this.gl.deleteFramebuffer(t.fbo);
  }

  // Back to the pool before the frame ends, when a picture is spent.
  give(t: Tex | null | undefined) {
    if (!t || !this.lent.has(t)) return;
    this.lent.delete(t);
    this.pool.push(t);
  }

  // Kept past the end of the frame, until it is handed back with `release`.
  hold(t: Tex) {
    this.lent.delete(t);
  }

  release(t: Tex) {
    this.pool.push(t);
  }

  endFrame() {
    for (const t of this.lent) this.pool.push(t);
    this.lent.clear();
  }

  // Everything the pool holds, when the size of the window changes.
  flush() {
    const gl = this.gl;
    for (const t of [...this.pool, ...this.lent]) {
      gl.deleteTexture(t.tex);
      gl.deleteFramebuffer(t.fbo);
    }
    this.pool = [];
    this.lent.clear();
  }

  // Runs `body` over `target` (or the canvas), with `u` as its uniforms.
  run(body: string, target: Tex | null, u: Record<string, Uniform>, vp?: [number, number]) {
    const gl = this.gl;
    const p = this.program(body);
    if (this.dry) return;
    gl.useProgram(p.prog);
    let unit = 0;
    for (const [name, v] of Object.entries(u)) {
      const loc = p.loc.get(name);
      if (loc === undefined || loc === null) continue;
      const type = p.types.get(name)!;
      if (type === gl.SAMPLER_2D) {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, v ? (v as Tex).tex : null);
        gl.uniform1i(loc, unit++);
        continue;
      }
      const a = typeof v === "number" ? [v] : (v as number[]);
      switch (type) {
        case gl.FLOAT: gl.uniform1fv(loc, a); break;
        case gl.FLOAT_VEC2: gl.uniform2fv(loc, a); break;
        case gl.FLOAT_VEC3: gl.uniform3fv(loc, a); break;
        case gl.FLOAT_VEC4: gl.uniform4fv(loc, a); break;
        case gl.FLOAT_MAT2: gl.uniformMatrix2fv(loc, false, a); break;
        case gl.FLOAT_MAT3: gl.uniformMatrix3fv(loc, false, a); break;
        case gl.INT: case gl.BOOL: gl.uniform1iv(loc, a.map(Math.round)); break;
        case gl.UNSIGNED_INT: gl.uniform1uiv(loc, a.map((x) => x >>> 0)); break;
        default: throw new Error("uniform type " + name);
      }
    }
    gl.bindFramebuffer(gl.FRAMEBUFFER, target ? target.fbo : null);
    const [w, h] = target ? [target.w, target.h] : vp!;
    gl.viewport(0, 0, w, h);
    gl.disable(gl.BLEND);
    gl.bindVertexArray(this.vao);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  // A pass that writes a new picture of the given size.
  pass(body: string, w: number, h: number, u: Record<string, Uniform>): Tex {
    const t = this.take(w, h, false);
    this.run(body, t, u);
    return t;
  }
}
