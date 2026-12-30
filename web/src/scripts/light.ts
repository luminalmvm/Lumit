// The light that marks Lumit Pro, as the application draws it
// (flutter_ui/shaders/pro_button.frag, ported line for line). Two lights, one
// for each key of the mark, stand opposite each other on an edge and go round
// it in about half a minute. They come to the pointer, and a press sends a
// ripple out from it.
//
// An element opts in with data-light:
//   edge   a lit edge round a dark face, for what leads to Pro
//   fill   lit through, for where Pro is paid for
//   band   the folded band across the top of the Pro window
// data-face is the colour inside an edge. On a choice, data-pick marks a label
// whose light is on only while its input is the one chosen.
//
// The style in global.css is the same thing standing still, and is what shows
// until this has drawn, without WebGL, and in a browser that draws without the
// graphics card. One WebGL context draws them all, and only what is on screen.
import { eachPage, until } from "./page";

type Point = [number, number];
type Kind = "edge" | "fill" | "band";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const MARGIN = 26;
const VERTEX = "attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}";
const SHARED = `precision highp float;
uniform vec2 uSize,uA,uB,uP;
uniform float uM,uPr,uR,uT,uWake,uCome,uFill,uStrong;
uniform vec3 uPulse,uFace,uJade,uBlue,uDeep;
vec3 screen(vec3 c){
  float l=c.x+.3963377774*c.y+.2158037573*c.z,m=c.x-.1055613458*c.y-.0638541728*c.z,s=c.x-.0894841775*c.y-1.291485548*c.z;
  l=l*l*l;m=m*m*m;s=s*s*s;
  vec3 v=clamp(vec3(4.0767416621*l-3.3077115913*m+.2309699292*s,-1.2684380046*l+2.6097574011*m-.3413193965*s,-.0041960863*l-.7034186147*m+1.707614701*s),0.,1.);
  return mix(v*12.92,1.055*pow(v,vec3(1./2.4))-.055,step(.0031308,v));
}
float grain(){return fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715))))-.5;}
`;
const EDGE = `${SHARED}
float box(vec2 p,vec2 h,float r){vec2 q=abs(p)-h+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
float fall(vec2 v,float reach){float q=dot(v,v)/(reach*reach);return 1./((1.+q)*(1.+q));}
float hem(vec4 gap,float deep){vec4 g=1.-exp(-gap/deep);return 1.-g.x*g.y*g.z*g.w;}
void main(){
  vec2 p=gl_FragCoord.xy/uPr;p.y=uSize.y+2.*uM-p.y;p-=uM+uSize*.5;
  vec2 h=uSize*.5;float d=box(p,h,uR),px=1./uPr;
  float inside=clamp(.5-d/px,0.,1.),rim=clamp(.5+(.5-abs(d+.5))/px,0.,1.),up=-p.y/h.y;
  float reach=min(mix(.30,.26,uWake)*uSize.x,130.)+12.;
  float a=fall(p-uA,reach),b=fall(p-uB,reach),ring=0.;
  if(uPulse.z>=0.){float r=length(p-uPulse.xy)-uPulse.z*uSize.x*1.05,wide=9.+26.*uPulse.z;ring=exp(-r*r/(wide*wide))*pow(1.-uPulse.z,1.4);}
  float lit=min((a+b)*uCome+ring,1.25),ja=a*a*a+.002,bl=b*b*b+.002;
  vec3 ink=(uJade*ja+uBlue*bl)/(ja+bl);
  ink=mix(uDeep,ink,smoothstep(0.,.5,a*1.6+b+ring*2.));
  vec2 to=p-uP;float spread=mix(52.,78.,uFill),pool=exp(-dot(to,to)/(2.*spread*spread))*uWake;
  vec3 white=vec3(.985,-.012,.006),lab,air;float halo;
  if(uFill<.5){
    vec4 gap=max(vec4(h.x-p.x,h.x+p.x,h.y-p.y,h.y+p.y),0.);
    float glow=(hem(gap,4.5)*.24+hem(gap,11.)*.075)*lit+pool*.055+ring*.09;
    lab=mix(uFace+vec3(.012*up,0.,0.),ink,clamp(glow,0.,.7));
    vec3 edge=mix(uFace+vec3(.12,0.,0.),ink,clamp(.10+lit*1.15,0.,1.));
    edge=mix(edge,white,clamp(.60*smoothstep(.5,1.15,lit)*(.6+.4*uWake)+ring*.5,0.,.85));
    lab=mix(lab,edge,rim);
    halo=(exp(-max(d,0.)/5.)*.10+exp(-max(d,0.)/17.)*.075)*lit*(.8+.3*uWake);air=ink;
  }else{
    float x=p.x/h.x,k=.5+.40*x+.10*sin(up*1.3+x*2.1+uT*.42)+.05*sin(x*4.3-uT*.31);
    lab=mix(uJade,uBlue,smoothstep(0.,1.,k));air=lab-vec3(.12,0.,0.);lab.x+=.030*up;
    lab=mix(lab,white,clamp(pool*.20+ring*.34,0.,.7));
    lab=mix(lab,white,rim*.55*smoothstep(-.1,1.,up));lab.x-=rim*.10*smoothstep(.1,1.,-up);
    float low=max(box(p-vec2(0.,4.),h-2.,max(uR-2.,0.)),0.);
    halo=(exp(-low/7.)*.20+exp(-low/18.)*.12)*(.7+.55*uWake)*uCome;
  }
  halo*=1.-smoothstep(uM*.45,uM,d);
  float n=grain()/255.;
  vec3 c=mix(screen(air)*halo,screen(lab),inside);float al=clamp(mix(halo,1.,inside)+n*(1.-inside),0.,1.);
  gl_FragColor=vec4(clamp(c+n,0.,al),al);
}`;
const BAND = `${SHARED}
vec3 turn(float at){float f=fract(at)*3.,k=smoothstep(0.,1.,fract(f));return f<1.?mix(uJade,uBlue,k):f<2.?mix(uBlue,uDeep,k):mix(uDeep,uJade,k);}
void main(){
  vec2 p=gl_FragCoord.xy/uPr;p.y=uSize.y-p.y;float x=p.x/uSize.x;
  float front=uSize.y*(.24+.07*sin(x*5.2+uT*.50)+.045*sin(x*9.1-uT*.33+1.7)),d=p.y-front;
  float tail=uSize.y*mix(.42,.76,.5+.5*sin(x*7.+uT*.4)),k=clamp(1.-d/tail,0.,1.);
  float below=k*k*k*(k*(6.*k-15.)+10.),above=pow(1.-clamp(-d/42.,0.,1.),2.3);
  float band=clamp((d>=0.?below*below:above)*uStrong,0.,1.);
  vec3 lab=turn(.58+.34*x+.035*uT+.0008*d);float u=(d+2.)/14.;
  lab=mix(lab,vec3(.99,0.,0.),.5*exp(-u*u));
  gl_FragColor=vec4(clamp(screen(lab)*band+grain()/255.,0.,1.),band);
}`;
const NAMES = ["uSize", "uA", "uB", "uP", "uM", "uPr", "uR", "uT", "uWake", "uCome", "uFill", "uStrong", "uPulse", "uFace", "uJade", "uBlue", "uDeep"] as const;
type Program = { is: WebGLProgram; at: Record<(typeof NAMES)[number], WebGLUniformLocation | null> };
type Press = { gl: WebGLRenderingContext; pad: HTMLCanvasElement; edge: Program; band: Program };

function lab(hex: string): Point | number[] {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)) as [number, number, number];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}
// The mark's two keys, and the blue key's deep end.
const JADE = lab("#6fdca8"), BLUE = lab("#86e2ff"), DEEP = lab("#2f6fe0");

let press: Press | null | undefined;
function open(): Press | null {
  if (press !== undefined) return press;
  press = null;
  if (document.documentElement.classList.contains("software")) return null;
  const pad = document.createElement("canvas");
  const gl = pad.getContext("webgl", { premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: true, failIfMajorPerformanceCaveat: true });
  if (!gl) return null;
  const make = (source: string): Program | null => {
    const is = gl.createProgram();
    for (const [kind, text] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, source]] as const) {
      const part = gl.createShader(kind);
      if (!part || !is) return null;
      gl.shaderSource(part, text);
      gl.compileShader(part);
      gl.attachShader(is, part);
    }
    gl.bindAttribLocation(is!, 0, "a");
    gl.linkProgram(is!);
    if (!gl.getProgramParameter(is!, gl.LINK_STATUS)) return null;
    return { is: is!, at: Object.fromEntries(NAMES.map((n) => [n, gl.getUniformLocation(is!, n)])) as Program["at"] };
  };
  const edge = make(EDGE), band = make(BAND);
  if (!edge || !band) return null;
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  gl.enable(gl.SCISSOR_TEST);
  // The graphics card can be taken away. The still style is under each canvas.
  pad.addEventListener("webglcontextlost", () => {
    press = null;
    for (const el of document.querySelectorAll(".is-lit")) el.classList.remove("is-lit");
  });
  return (press = { gl, pad, edge, band });
}

// A point part of the way round the edge, by its length, so both lights keep
// one speed along the sides and round the corners.
function round(turn: number, w: number, h: number, r: number): Point {
  const across = w - 2 * r, down = h - 2 * r, bend = (Math.PI * r) / 2, half = across + down + 2 * bend;
  let s = (((turn % 1) + 1) % 1) * 2 * half;
  const sign = s < half ? 1 : -1;
  if (s >= half) s -= half;
  const x = w / 2, y = h / 2;
  const corner = (cx: number, cy: number, from: number, along: number): Point => [cx + r * Math.cos(from + along / r), cy + r * Math.sin(from + along / r)];
  let at: Point;
  if (s < across) at = [-x + r + s, -y];
  else if (s < across + bend) at = corner(x - r, -y + r, -Math.PI / 2, s - across);
  else if (s < across + bend + down) at = [x, -y + r + s - across - bend];
  else at = corner(x - r, y - r, 0, s - across - bend - down);
  return [at[0] * sign, at[1] * sign];
}

class Light {
  private readonly canvas = document.createElement("canvas");
  private readonly ctx = this.canvas.getContext("2d");
  private readonly kind: Kind;
  private readonly face: number[];
  private readonly input: HTMLInputElement | null;
  private a: Point = [0, 0];
  private b: Point = [0, 0];
  private p: Point = [0, 0];
  private to: Point = [0, 0];
  private from: Point = [0, 0];
  private away: Point | null = null;
  private over = false;
  private wake = 0;
  private come = 0;
  private on = 1;
  private lift = 1.4;
  private pulse = -1;
  private turn = 0.04;
  private placed = false;
  shown = false;

  constructor(readonly el: HTMLElement, signal: AbortSignal) {
    this.kind = el.dataset.light as Kind;
    this.face = lab(el.dataset.face ?? "#131517");
    this.input = el.dataset.pick === undefined ? null : (el.closest("label")?.querySelector("input") ?? null);
    this.canvas.className = "light";
    this.canvas.setAttribute("aria-hidden", "true");
    if (this.input) {
      this.on = this.input.checked ? 1 : 0;
      // Every one of the group hears the change, and the light crosses from
      // the side the other one is on.
      const group = this.input.name, form = this.input.form;
      form?.addEventListener("change", (e) => {
        const t = e.target as HTMLInputElement;
        if (t.name === group) this.cross(t);
      }, { signal });
    }
    if (this.kind === "band") return;
    const at = (e: PointerEvent): Point => {
      const box = el.getBoundingClientRect();
      return [e.clientX - box.left - box.width / 2, e.clientY - box.top - box.height / 2];
    };
    el.addEventListener("pointerenter", (e) => {
      if (e.pointerType === "touch") return;
      this.over = true;
      this.to = at(e);
      if (this.wake < 0.05) this.p = [...this.to];
      if (calm) this.still();
    }, { signal });
    el.addEventListener("pointermove", (e) => (this.to = at(e)), { signal });
    el.addEventListener("pointerleave", () => {
      this.over = false;
      if (calm) this.still();
    }, { signal });
    if (calm || !el.matches("a, button")) return;
    const send = (from: Point) => {
      this.pulse = 0;
      this.from = from;
    };
    el.addEventListener("pointerdown", (e) => send(at(e)), { signal });
    el.addEventListener("keydown", (e) => {
      if ((e.key === "Enter" || e.key === " ") && !e.repeat) send([0, 0]);
    }, { signal });
  }

  private get chosen() {
    return !this.input || this.input.checked;
  }

  private cross(chosen: HTMLInputElement) {
    if (calm) return this.still();
    const side = this.el.offsetWidth / 2;
    const others = [...(this.input!.form?.querySelectorAll<HTMLInputElement>(`input[name="${this.input!.name}"]`) ?? [])];
    const mine = others.indexOf(this.input!);
    if (this.input === chosen) {
      const x = mine > 0 ? -side : side;
      this.a = [x, -8];
      this.b = [x, 8];
      this.away = null;
    } else {
      this.away = [others.indexOf(chosen) > mine ? side : -side, 0];
    }
  }

  still() {
    this.come = 1;
    this.on = this.chosen ? 1 : 0;
    this.wake = this.over ? 1 : 0;
    this.p = [...this.to];
    this.lift = 0;
    this.placed = false;
    this.draw(2.2);
  }

  get quick() {
    return this.over || this.pulse >= 0 || this.come < 1 || this.wake > 0.01 || Math.abs(this.on - +this.chosen) > 0.01;
  }

  step(dt: number) {
    const w = this.el.offsetWidth, h = this.el.offsetHeight;
    if (!w) return;
    const ease = (rate: number) => 1 - Math.exp(-dt * rate);
    this.come = Math.min(1, this.come + dt / 1.1);
    this.on += (+this.chosen - this.on) * ease(this.chosen ? 9 : 7);
    this.wake += (+this.over - this.wake) * ease(this.over ? 11 : 5);
    this.lift *= Math.exp(-dt * 1.1);
    this.turn += (dt / 26) * (1 - this.wake);
    if (this.pulse >= 0) {
      this.pulse += dt / 0.75;
      if (this.pulse >= 1) this.pulse = -1;
    }
    const r = this.radius(h), apart = Math.min(26, w * 0.12);
    const ends: [Point, Point] = this.away
      ? [this.away, this.away]
      : this.over
        ? [[this.p[0] - apart, this.p[1]], [this.p[0] + apart, this.p[1]]]
        : [round(this.turn, w, h, r), round(this.turn + 0.5, w, h, r)];
    const pull = ease(this.away ? 14 : this.over ? 12 : this.come < 1 ? 5 : 3.2);
    for (const i of [0, 1] as const) {
      this.p[i] += (this.to[i] - this.p[i]) * ease(16);
      this.a[i] += (ends[0][i] - this.a[i]) * pull;
      this.b[i] += (ends[1][i] - this.b[i]) * pull;
    }
  }

  private corner = 0;
  private radius(h: number) {
    return Math.min(this.corner, h / 2, this.el.offsetWidth / 2);
  }

  draw(time: number) {
    const got = open(), { el, canvas, ctx } = this;
    const w = el.offsetWidth, h = el.offsetHeight;
    if (!got || !ctx || !w || !h) return;
    // A label set as text takes the canvas out with the old one.
    if (canvas.parentNode !== el) el.prepend(canvas);
    const { gl, pad } = got;
    const wide = this.kind === "band", m = wide ? 0 : MARGIN;
    // A band is soft all over, so half its pixels look the same.
    const ratio = Math.max(devicePixelRatio || 1, 1) * (wide ? 0.5 : 1);
    const W = Math.round((w + 2 * m) * ratio), H = Math.round((h + 2 * m) * ratio);
    if (canvas.width !== W || canvas.height !== H) {
      canvas.width = W;
      canvas.height = H;
      // Placed from inside the border, so the border's width comes off too.
      Object.assign(canvas.style, { left: `${-m - el.clientLeft}px`, top: `${-m - el.clientTop}px`, width: `${w + 2 * m}px`, height: `${h + 2 * m}px` });
      this.corner = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
      this.placed = false;
    }
    const r = this.radius(h);
    if (!this.placed) {
      this.placed = true;
      this.a = this.come < 1 ? [0, -h / 2] : round(this.turn, w, h, r);
      this.b = this.come < 1 ? [0, -h / 2] : round(this.turn + 0.5, w, h, r);
    }
    if (pad.width < W || pad.height < H) {
      pad.width = Math.max(W, pad.width);
      pad.height = Math.max(H, pad.height);
    }
    const { is, at } = wide ? got.band : got.edge;
    gl.useProgram(is);
    gl.viewport(0, 0, W, H);
    gl.scissor(0, 0, W, H);
    gl.uniform2f(at.uSize, w, h);
    gl.uniform2fv(at.uA, this.a);
    gl.uniform2fv(at.uB, this.b);
    gl.uniform2fv(at.uP, this.p);
    gl.uniform1f(at.uM, m);
    gl.uniform1f(at.uPr, ratio);
    gl.uniform1f(at.uR, r);
    gl.uniform1f(at.uT, time);
    gl.uniform1f(at.uWake, this.wake);
    gl.uniform1f(at.uCome, (1 - (1 - this.come) ** 3) * this.on);
    gl.uniform1f(at.uFill, this.kind === "fill" ? 1 : 0);
    gl.uniform1f(at.uStrong, (0.55 + 0.4 * Math.min(1, this.lift)) * (1 - (1 - this.come) ** 3));
    gl.uniform3f(at.uPulse, this.from[0], this.from[1], this.pulse < 0 ? -1 : 1 - (1 - this.pulse) ** 2);
    gl.uniform3fv(at.uFace, this.face);
    gl.uniform3fv(at.uJade, JADE);
    gl.uniform3fv(at.uBlue, BLUE);
    gl.uniform3fv(at.uDeep, DEEP);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    ctx.clearRect(0, 0, W, H);
    ctx.drawImage(pad, 0, pad.height - H, W, H, 0, 0, W, H);
    el.classList.add("is-lit");
  }
}

eachPage((signal) => {
  const marked = [...document.querySelectorAll<HTMLElement>("[data-light]")];
  if (!marked.length || !open()) return;
  const lights = marked.map((el) => new Light(el, signal));
  const of = (el: Element) => lights.find((l) => l.el === el);
  if (calm) {
    const fit = until(signal, new ResizeObserver((all) => all.forEach((e) => of(e.target)?.still())));
    marked.forEach((el) => fit.observe(el));
    return;
  }
  let running = false, last = 0;
  const frame = (now: number) => {
    const live = lights.filter((l) => l.shown);
    if (signal.aborted || document.hidden || !live.length) {
      running = false;
      return;
    }
    requestAnimationFrame(frame);
    const dt = (now - last) / 1000;
    // Thirty a second is enough for a light this slow, until it is touched.
    if (dt < 0.031 && !live.some((l) => l.quick)) return;
    last = now;
    for (const light of live) {
      light.step(Math.min(dt, 0.05));
      light.draw(now / 1000);
    }
  };
  const run = () => {
    if (running || document.hidden || signal.aborted) return;
    running = true;
    last = performance.now();
    requestAnimationFrame(frame);
  };
  const seen = until(signal, new IntersectionObserver((all) => {
    for (const e of all) {
      const light = of(e.target);
      if (light) light.shown = e.isIntersecting;
    }
    run();
  }));
  marked.forEach((el) => seen.observe(el));
  document.addEventListener("visibilitychange", run, { signal });
});
