// The curve on the home page (Curve.astro) and the eight layers that move by it.
import { eachPage, until } from "../page";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
type Curve = [number, number, number, number];
const N = 160;

// The curve as a table of heights, one for each step along it.
function table([x1, y1, x2, y2]: Curve) {
  const bez = (a: number, b: number, t: number) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
  const out = new Float32Array(N + 1);
  let t = 0;
  for (let i = 0; i <= N; i++) {
    const x = i / N;
    let lo = t;
    let hi = 1;
    for (let k = 0; k < 22; k++) {
      t = (lo + hi) / 2;
      if (bez(x1, x2, t) < x) lo = t;
      else hi = t;
    }
    out[i] = bez(y1, y2, t);
    t = lo;
  }
  return out;
}

eachPage((signal) => {
  const root = document.querySelector<HTMLElement>("[data-curve]");
  if (!root) return;
  const graph = root.querySelector<HTMLElement>("[data-graph]")!;
  const canvas = root.querySelector<HTMLCanvasElement>("[data-stage]")!;
  const ctx = canvas.getContext("2d")!;
  const line = root.querySelector<SVGPathElement>("[data-line]")!;
  const arms = [...root.querySelectorAll<SVGPathElement>("[data-arm]")];
  const handles = [...root.querySelectorAll<HTMLButtonElement>("[data-handle]")];
  const dot = root.querySelector<HTMLElement>("[data-dot]")!;
  const nums = root.querySelector<HTMLElement>("[data-nums]")!;
  const presets = [...root.querySelectorAll<HTMLButtonElement>("[data-preset]")];
  const css = getComputedStyle(document.documentElement);
  const colours = canvas.dataset.labels!.split(" ").map((n) => css.getPropertyValue(`--label-${n}`).trim());

  let curve = root.dataset.curve!.split(" ").map(Number) as Curve;
  let heights = table(curve);
  // The graph runs from one half below nought to one half above one.
  const top = (y: number) => (1.5 - y) * 100;
  const at = (x: number) => {
    const f = Math.min(1, Math.max(0, x)) * N;
    const i = Math.min(N - 1, Math.floor(f));
    return heights[i] + (heights[i + 1] - heights[i]) * (f - i);
  };

  const set = (next: Curve) => {
    curve = next;
    heights = table(curve);
    const [x1, y1, x2, y2] = curve;
    line.setAttribute("d", `M0 150C${x1 * 100} ${top(y1)} ${x2 * 100} ${top(y2)} 100 50`);
    arms[0].setAttribute("d", `M0 150L${x1 * 100} ${top(y1)}`);
    arms[1].setAttribute("d", `M100 50L${x2 * 100} ${top(y2)}`);
    handles.forEach((h, i) => {
      h.style.left = `${curve[i * 2] * 100}%`;
      h.style.top = `${top(curve[i * 2 + 1]) / 2}%`;
      h.title = `${curve[i * 2].toFixed(2)}, ${curve[i * 2 + 1].toFixed(2)}`;
    });
    nums.textContent = curve.map((v) => v.toFixed(2)).join("  ");
    if (calm) draw(0);
  };
  const press = (name: HTMLElement | null) => {
    for (const p of presets) p.setAttribute("aria-pressed", String(p === name));
  };

  // ---- the handles ----
  let going = 0;
  const move = (i: number, x: number, y: number) => {
    cancelAnimationFrame(going);
    const next = [...curve] as Curve;
    next[i * 2] = Math.min(1, Math.max(0, x));
    next[i * 2 + 1] = Math.min(1.45, Math.max(-0.45, y));
    press(null);
    set(next);
  };
  const follow = (e: PointerEvent, i: number) => {
    const r = graph.getBoundingClientRect();
    move(i, (e.clientX - r.left) / r.width, 1.5 - ((e.clientY - r.top) / r.height) * 2);
  };
  let held = -1;
  graph.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    const on = handles.indexOf(e.target as HTMLButtonElement);
    // A mouse takes the nearer handle from anywhere. A finger has to be on one,
    // or the page could not be scrolled from here.
    if (on < 0 && e.pointerType !== "mouse") return;
    const r = graph.getBoundingClientRect();
    const far = (i: number) => Math.hypot(e.clientX - r.left - curve[i * 2] * r.width, e.clientY - r.top - (top(curve[i * 2 + 1]) / 200) * r.height);
    held = on >= 0 ? on : far(0) < far(1) ? 0 : 1;
    graph.setPointerCapture(e.pointerId);
    handles[held].classList.add("held");
    handles[held].focus({ preventScroll: true });
    e.preventDefault();
    if (on < 0) follow(e, held);
  });
  graph.addEventListener("pointermove", (e) => held >= 0 && follow(e, held));
  for (const end of ["pointerup", "pointercancel"] as const) {
    graph.addEventListener(end, () => {
      if (held >= 0) handles[held].classList.remove("held");
      held = -1;
    });
  }
  handles.forEach((h, i) =>
    h.addEventListener("keydown", (e) => {
      const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
      if (!d) return;
      e.preventDefault();
      const step = e.shiftKey ? 0.1 : 0.02;
      move(i, curve[i * 2] + d[0] * step, curve[i * 2 + 1] + d[1] * step);
    }),
  );
  for (const p of presets) {
    p.addEventListener("click", () => {
      const to = p.dataset.preset!.split(" ").map(Number) as Curve;
      press(p);
      cancelAnimationFrame(going);
      if (calm) return set(to);
      const from = curve;
      const start = performance.now();
      const step = (now: number) => {
        const k = 1 - (1 - Math.min(1, (now - start) / 420)) ** 4;
        set(from.map((v, i) => v + (to[i] - v) * k) as Curve);
        if (k < 1) going = requestAnimationFrame(step);
      };
      going = requestAnimationFrame(step);
    });
  }

  // ---- the layers ----
  const MOVE = 1.15;
  const REST = 0.42;
  const LATE = 0.075;
  const TRAIL = 16;
  let w = 0;
  let h = 0;
  const size = () => {
    const dpr = Math.min(2, devicePixelRatio || 1);
    w = canvas.clientWidth;
    h = canvas.clientHeight;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  };
  // How far along the curve a layer is: there, a rest, back the same way, a rest.
  const along = (t: number) => {
    const loop = 2 * (MOVE + REST);
    const u = ((t % loop) + loop) % loop;
    if (u < MOVE) return u / MOVE;
    if (u < MOVE + REST) return 1;
    if (u < 2 * MOVE + REST) return 1 - (u - MOVE - REST) / MOVE;
    return 0;
  };
  const diamond = (x: number, y: number, r: number, turn: number) => {
    ctx.save();
    ctx.translate(x, y);
    ctx.rotate(Math.PI / 4 + turn);
    ctx.beginPath();
    ctx.roundRect(-r, -r, r * 2, r * 2, r * 0.22);
    ctx.fill();
    ctx.restore();
  };
  const draw = (t: number) => {
    ctx.clearRect(0, 0, w, h);
    const n = colours.length;
    const gap = w / (n + 0.4);
    const r = Math.min(gap * 0.29, h * 0.055);
    colours.forEach((c, i) => {
      const x = gap * (i + 0.7);
      ctx.fillStyle = c;
      // With no motion to look at, the steps of the whole move stand together.
      for (let j = calm ? 12 : TRAIL; j >= 0; j--) {
        const u = calm ? 1 - j / 12 : along(t - i * LATE - j * 0.026);
        const v = at(u);
        ctx.globalAlpha = j ? (calm ? 0.28 : 0.34 * (1 - j / (TRAIL + 1)) ** 1.6) : 1;
        diamond(x, (0.75 - v / 2) * h, j ? r * (calm ? 0.6 : 0.92 - j * 0.03) : r, v * Math.PI);
      }
    });
    ctx.globalAlpha = 1;
    const u = calm ? 1 : along(t);
    dot.style.left = `${u * 100}%`;
    dot.style.top = `${top(at(u)) / 2}%`;
  };

  let frame = 0;
  let seen = false;
  const run = (now: number) => {
    draw(now / 1000);
    frame = seen ? requestAnimationFrame(run) : 0;
  };
  until(
    signal,
    new ResizeObserver(() => {
      size();
      draw(performance.now() / 1000);
    }),
  ).observe(canvas);
  until(
    signal,
    new IntersectionObserver(([e]) => {
      seen = e.isIntersecting;
      if (seen && !calm && !frame) frame = requestAnimationFrame(run);
    }),
  ).observe(canvas);
  signal.addEventListener("abort", () => (cancelAnimationFrame(frame), cancelAnimationFrame(going)), { once: true });
  size();
  set(curve);
});
