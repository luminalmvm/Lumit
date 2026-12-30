// Lumit's six workspaces on the home page (Inside.astro). They take turns until
// one is chosen. A change is drawn on a canvas from the two
// recordings: each panel goes from its place in one workspace to its place in the
// next, emptied on the way and filled as it lands, and never stretched. The
// Viewer's picture goes whole. The recordings are all of the same four seconds,
// so the one coming in is told the time by the one going.
//
// Drawing from a clip that is playing is slow in Safari, and in any browser
// without the graphics card (html.software, Base.astro). There a change is drawn
// from one frame of each recording, held until it has landed. So is every change
// after one that ran late. Without the card the clips are smaller as well.
import { eachPage, goLight, isLight, until } from "../page";

type Box = [x: number, y: number, w: number, h: number];
type Place = {
  /** Where each panel is, on a window 1600 by 900. */
  panels: Partial<Record<Panel, Box>>;
  /** The Viewer's picture, and the height of the bars over and under it. */
  picture: Box;
  bars: [number, number];
};
const PANELS = ["bar", "left", "right", "scopes", "grade", "time", "viewer"] as const;
type Panel = (typeof PANELS)[number];

const WIDE = 1600;
const TIME = 950; // ms
const TURN = 4200; // how long each one is up
const LIFT = 7; // how far apart the panels come on the way
const GROUND = "#08090b";
const PANEL = "#18191d";
const STAGE = "#0e0e0e";

let slow = navigator.vendor.startsWith("Apple");
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;

const mix = (a: number, b: number, k: number) => a + (b - a) * k;
const between = (a: Box, b: Box, k: number): Box => [mix(a[0], b[0], k), mix(a[1], b[1], k), mix(a[2], b[2], k), mix(a[3], b[3], k)];
const smooth = (a: number, b: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - a) / (b - a)));
  return t * t * (3 - 2 * t);
};
// Off quickly, and a long way in to land.
const ease = (t: number) => 1 - (1 - smooth(0, 1, t)) ** 1.8;

eachPage((signal) => {
  const root = document.querySelector<HTMLElement>("[data-inside]");
  if (!root) return;
  const track = root.querySelector<HTMLElement>("[data-track]")!;
  const app = root.querySelector<HTMLElement>("[data-app]")!;
  const canvas = root.querySelector<HTMLCanvasElement>("[data-draw]")!;
  const c = canvas.getContext("2d", { alpha: false });
  const tabs = [...root.querySelectorAll<HTMLButtonElement>("[role=tab]")];
  const places = JSON.parse(root.dataset.places!) as Place[];
  const views = [...root.querySelectorAll<HTMLElement>("[data-view]")].map((el, i) => ({
    el,
    still: el.querySelector("img")!,
    clip: el.querySelector("video")!,
    held: null as HTMLCanvasElement | null,
    ...places[i],
  }));

  // A panel a workspace does not have is shut against the edge it comes from.
  const box = (i: number, name: Panel): Box => {
    const p = places[i].panels;
    if (p[name]) return p[name];
    const [x, y, w, h] = name === "scopes" ? p.right! : ([0, 0, WIDE, 900] as Box);
    return [x, y + h, w, 0];
  };

  let on = 0;
  let seen = false;
  let small = false; // the small clips are in place
  const moves = () => !calm.matches && !saveData && !!c;

  // ---- drawing ----
  let at = Object.fromEntries(PANELS.map((n) => [n, box(0, n)])) as Record<Panel, Box>;
  let picture = views[0].picture;
  let bars = views[0].bars;
  let shares = views.map((_, i) => (i ? 0 : 1)); // how much of each workspace's picture is showing
  let fills = [...shares]; // and of its panels' contents
  let lift = 0;
  let from = { at, picture, bars, shares, fills, lift, t: 0 };
  let frame = 0;
  let drawn = 0; // when the last frame was
  let late = 0; // how many have been, this change

  const source = (v: (typeof views)[number]) => {
    if (v.held) return { s: v.held, k: v.held.width / WIDE };
    if (v.clip.readyState >= 2 && !slow) return { s: v.clip, k: v.clip.videoWidth / WIDE };
    return v.still.complete && v.still.naturalWidth ? { s: v.still, k: v.still.naturalWidth / WIDE } : null;
  };
  const keep = (v: (typeof views)[number]) => {
    if (v.clip.readyState < 2) return;
    v.held ??= document.createElement("canvas");
    v.held.width = canvas.width;
    v.held.height = canvas.height;
    v.held.getContext("2d", { alpha: false })!.drawImage(v.clip, 0, 0, canvas.width, canvas.height);
  };
  // Part of a recording at its own size, cut to what there is room for. `ax` is
  // what it keeps to: 0 the left, 0.5 the middle, 1 the right.
  const part = (src: NonNullable<ReturnType<typeof source>>, b: Box, r: Box, ax: number) => {
    const w = Math.min(b[2], r[2]);
    const h = Math.min(b[3], r[3]);
    if (w < 1 || h < 1) return;
    c!.drawImage(src.s, (b[0] + (b[2] - w) * ax) * src.k, b[1] * src.k, w * src.k, h * src.k, r[0] + (r[2] - w) * ax, r[1], w, h);
  };
  const draw = () => {
    if (!c) return;
    c.setTransform(canvas.width / WIDE, 0, 0, canvas.width / WIDE, 0, 0);
    c.fillStyle = GROUND;
    c.fillRect(0, 0, WIDE, 900);
    const list = views.map((v, i) => ({ v, i, share: shares[i], fill: fills[i], src: shares[i] + fills[i] > 0.004 ? source(v) : null })).filter((d) => d.src);
    type Each = (d: (typeof list)[number], src: NonNullable<ReturnType<typeof source>>) => void;
    // Laid over one another and still solid: each covers its share of what has
    // been put down so far.
    const cross = (each: Each) => {
      let sum = 0;
      for (const d of list) {
        if (d.share < 0.004) continue;
        sum += d.share;
        c.globalAlpha = d.share / sum;
        each(d, d.src!);
      }
      c.globalAlpha = 1;
    };
    const fill = (each: Each) => {
      for (const d of list) {
        c.globalAlpha = d.fill;
        if (d.fill > 0.004) each(d, d.src!);
      }
      c.globalAlpha = 1;
    };
    for (const name of PANELS) {
      const [x, y, w, h] = at[name];
      if (name === "bar") {
        cross((d, src) => part(src, d.v.panels.bar!, at.bar, 0));
        continue;
      }
      const r: Box = [x + lift, y + lift, w - 2 * lift, h - 2 * lift];
      if (r[2] < 2 || r[3] < 2) continue;
      const edge = () => (c.beginPath(), lift ? c.roundRect(...r, lift * 1.8) : c.rect(...r));
      c.save();
      if (lift && !isLight()) {
        c.shadowColor = `rgb(0 0 0 / ${lift / LIFT})`;
        c.shadowBlur = (lift / LIFT) * 40;
      }
      edge();
      c.fillStyle = PANEL;
      c.fill();
      c.shadowColor = "transparent";
      c.clip();
      if (name !== "viewer") {
        fill((d, src) => d.v.panels[name] && part(src, d.v.panels[name], at[name], 0));
      } else {
        const [top, foot] = bars;
        c.fillStyle = STAGE;
        c.fillRect(x, y + top, w, h - top - foot);
        // What is at the ends of its bars stays there, and in the middle too.
        const third = (b: Box, n: number): Box => [b[0] + (b[2] * n) / 3, b[1], b[2] / 3, b[3]];
        fill((d, src) => {
          const [bx, by, bw, bh] = d.v.panels.viewer!;
          const [t, f] = d.v.bars;
          for (const n of [0, 1, 2]) {
            part(src, third([bx, by, bw, t], n), third([x, y, w, top], n), n / 2);
            part(src, third([bx, by + bh - f, bw, f], n), third([x, y + h - foot, w, foot], n), n / 2);
          }
        });
        cross((d, src) => {
          const [px, py, pw, ph] = d.v.picture;
          c.drawImage(src.s, px * src.k, py * src.k, pw * src.k, ph * src.k, ...picture);
        });
      }
      if (lift) {
        edge();
        c.strokeStyle = `rgb(255 255 255 / ${(0.22 * lift) / LIFT})`;
        c.lineWidth = 2;
        c.stroke();
      }
      c.restore();
    }
  };

  const land = () => {
    frame = 0;
    if (late > 3) {
      if (slow) goLight();
      slow = true;
    }
    views.forEach((v, i) => {
      v.el.classList.toggle("on", i === on);
      if (i !== on) v.clip.pause();
      v.held = null;
    });
    play();
    // The window under it is up before the drawing is taken away.
    requestAnimationFrame(() => requestAnimationFrame(() => !frame && app.classList.remove("moving")));
    for (const n of [on + 1, on - 1]) if (views[n] && moves()) views[n].clip.preload = "auto";
  };
  const step = (now: number) => {
    if (now - drawn > 45) late++;
    drawn = now;
    const t = Math.min(1, (now - from.t) / TIME);
    for (const [n, name] of PANELS.entries()) {
      // They set off one after another, close together.
      const k = ease(Math.min(1, Math.max(0, t * 1.12 - n * 0.02)));
      at[name] = between(from.at[name], box(on, name), k);
    }
    const k = ease(Math.min(1, Math.max(0, t * 1.12 - 0.12)));
    picture = between(from.picture, views[on].picture, k);
    bars = [mix(from.bars[0], views[on].bars[0], k), mix(from.bars[1], views[on].bars[1], k)];
    shares = from.shares.map((was, i) => mix(was, i === on ? 1 : 0, smooth(0.3, 0.44, t)));
    fills = from.fills.map((was, i) => (i === on ? mix(was, 1, smooth(0.32, 0.78, t)) : was * (1 - smooth(0, 0.3, t))));
    lift = Math.max(from.lift * (1 - smooth(0, 0.5, t)), LIFT * smooth(0, 0.25, t) * (1 - smooth(0.5, 1, t)));
    draw();
    if (t < 1) frame = requestAnimationFrame(step);
    else land();
  };

  // ---- which one is up ----
  const show = (i: number) => {
    if (i === on) return;
    const last = views[on];
    on = i;
    const next = views[i];
    tabs.forEach((t, k) => {
      t.setAttribute("aria-selected", String(k === i));
      t.tabIndex = k === i ? 0 : -1;
    });
    app.style.setProperty("--x", next.el.dataset.view!);
    // On a phone the names are a row to be pushed along.
    const row = tabs[i].parentElement!;
    row.scrollTo({ left: tabs[i].offsetLeft - (row.clientWidth - tabs[i].offsetWidth) / 2, behavior: calm.matches ? "auto" : "smooth" });
    if (!moves()) {
      at = Object.fromEntries(PANELS.map((n) => [n, box(i, n)])) as typeof at;
      ({ picture, bars } = next);
      shares = fills = views.map((_, k) => (k === i ? 1 : 0));
      return land();
    }
    if (!frame) {
      const w = isLight() ? Math.min(WIDE, app.clientWidth) : Math.min(2560, Math.round(app.clientWidth * Math.min(2, devicePixelRatio || 1)));
      if (canvas.width !== w) (canvas.width = w), (canvas.height = Math.round((w * 9) / 16));
    }
    if (slow) {
      last.clip.pause();
      last.held || keep(last);
      next.clip.addEventListener("seeked", () => frame && keep(next), { once: true, signal });
    }
    // A little ahead, for the time it takes to get there.
    const tell = () => (next.clip.currentTime = last.clip.currentTime + (slow ? 0 : 0.03));
    if (next.clip.readyState >= 1) tell();
    else next.clip.addEventListener("loadedmetadata", tell, { once: true });
    if (!slow) play();
    from = { at: { ...at }, picture, bars, shares, fills, lift, t: performance.now() };
    if (!frame) {
      late = 0;
      drawn = from.t;
      draw();
      app.classList.add("moving");
      frame = requestAnimationFrame(step);
    }
  };
  const play = () => {
    if (seen && moves()) views[on].clip.play().catch(() => {});
  };
  for (const v of views) v.clip.addEventListener("playing", () => v.clip.classList.add("playing"), { once: true, signal });

  // ---- the page ----
  let due = 0;
  let chosen = false;
  const wait = () => {
    clearTimeout(due);
    if (!seen || chosen || !moves()) return;
    due = window.setTimeout(() => (show((on + 1) % views.length), wait()), TURN);
  };
  calm.addEventListener("change", wait, { signal });

  const go = (i: number) => {
    chosen = true;
    wait();
    show(i);
  };
  for (const [i, tab] of tabs.entries()) {
    tab.addEventListener("click", () => go(i));
    tab.addEventListener("keydown", (e) => {
      const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      const next = (to + tabs.length) % tabs.length;
      tabs[next].focus({ preventScroll: true });
      go(next);
    });
  }
  until(
    signal,
    new IntersectionObserver(
      ([e]) => {
        seen = e.isIntersecting;
        wait();
        if (seen && isLight() && !small) {
          small = slow = true;
          for (const { clip } of views) clip.src = clip.dataset.small!;
        }
        if (seen) {
          play();
          if (moves() && views[on + 1]) views[on + 1].clip.preload = "auto";
        } else for (const v of views) v.clip.pause();
      },
      { rootMargin: "-10% 0px" },
    ),
  ).observe(track);
  signal.addEventListener("abort", () => (cancelAnimationFrame(frame), clearTimeout(due)), { once: true });
});
