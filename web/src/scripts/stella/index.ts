// Mounts the live Stella film on a canvas: the RENDER comp drawn as the
// project draws it, cropped and fitted as the old clip was, at the film's own
// 30 frames a second, looping every 8 seconds. It answers false when it
// cannot run (no WebGL2 or no float targets), and the caller keeps the clip.

import { pacer } from "../page";
import { Stella } from "./render";

// The clip was the 1300 by 730 band of the 1300 square from row 330.
const BAND = [0, 330, 1300, 730];
const LOOP = 240;
// Where the star starts its run in the 1300 square (it wanders about 15
// either way over the loop), and where it is put in the canvas, as shares of
// its width and height before the flip. Turned over and with the film's
// own 6 per cent, that is about 80 per cent across and 68 down: the lower
// right third, clear of the words. The band is cut 12 per cent closer to
// leave room to move it there.
const FOCUS = [362, 910];
const AIM = [0.21, 0.67];
const ZOOM = 1.12;
// The square is drawn at one of these steps while the window is being
// resized, so the pictures it needs are not made again on every frame.
const STEP = 1.12;

// The renderer on each canvas, or null where it cannot run. A canvas keeps
// its renderer while the visitor is on other pages.
const made = new WeakMap<HTMLCanvasElement, Stella | null>();
// How to set a mounted canvas drawing again at once, rather than a frame
// later when the browser reports it can be seen.
const wakers = new WeakMap<HTMLCanvasElement, () => void>();

// The canvas size, the crop of the square and the square drawn for a box of
// width by height CSS pixels.
function measure(width: number, height: number, quality: number, stepped = false) {
  const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
  const w = Math.max(1, Math.min(Math.round(width * dpr), 2560));
  const h = Math.max(1, Math.round((height / Math.max(width, 1)) * w));
  // Cover, as object-fit did for the clip: the band cut to the canvas shape,
  // a little closer, then moved to put the star where it is aimed and kept
  // inside the square.
  const a = w / h;
  const cw = (a >= BAND[2] / BAND[3] ? BAND[2] : BAND[3] * a) / ZOOM;
  const ch = cw / a;
  const x = Math.min(Math.max(FOCUS[0] - AIM[0] * cw, 0), 1300 - cw);
  const y = Math.min(Math.max(FOCUS[1] - AIM[1] * ch, 0), 1300 - ch);
  const crop = [x, y, cw, ch];
  // The square drawn so the crop meets the canvas pixel for pixel, at most
  // one and a half times the project's own size before the zoom.
  let size = Math.min((w / cw) * 1300, 1950 * ZOOM) * quality;
  if (stepped) size = Math.min(1300 * STEP ** Math.round(Math.log(size / 1300) / Math.log(STEP)), 1950 * ZOOM);
  return { w, h, crop, size: Math.round(size) };
}

// The renderer for a canvas, made once. Every program the loop uses is
// started compiling here, without drawing and without waiting for any of
// them, so they compile side by side while the page goes on loading.
function prepare(canvas: HTMLCanvasElement): Stella | null {
  let S = made.get(canvas);
  if (S !== undefined) return S;
  S = null;
  try {
    const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, stencil: false, premultipliedAlpha: false, powerPreference: "high-performance" });
    if (gl) {
      // A lost context takes everything made on it, so the canvas has no
      // renderer from then on and the caller keeps the clip.
      canvas.addEventListener("webglcontextlost", () => made.set(canvas, null), { once: true });
      S = new Stella(gl);
      // A dry pass over the loop, a frame in eight, at the size the hero
      // would have in this window. It only names the programs.
      const m = measure(innerWidth, Math.max(innerHeight, 680), 1);
      S.G.dry = true;
      for (let f = 0; f < LOOP; f += 8) S.drawHero(f / 30, m.size, m.crop, m.w, m.h);
      S.G.dry = false;
    }
  } catch {
    S = null;
  }
  made.set(canvas, S);
  return S;
}

// For another page: the hero's renderer made ahead, on the canvas that is
// carried to the home page, so arriving there does not wait for it.
export function prepareStella(canvas: HTMLCanvasElement): boolean {
  return !!prepare(canvas);
}

export function mountStella(canvas: HTMLCanvasElement, onReady: () => void, onFail: (slow: boolean) => void): boolean {
  const S = prepare(canvas);
  if (!S) return false;
  // Once a canvas, which then draws whenever it can be seen.
  if (wakers.has(canvas)) return true;

  let w = 0, h = 0, size = 0, warm = false;
  // How much of the full resolution is drawn; lowered when frames run long.
  let quality = 1;
  let crop = BAND;
  // While the window is being resized the square is drawn at a step, and at
  // its own size again once the window has been still for a moment.
  let resizing = false;
  // Sizes the canvas to its box. Only a change is set, because setting the
  // size empties the canvas. True when it was emptied.
  const fit = (stepped = false) => {
    const r = canvas.getBoundingClientRect();
    const m = measure(r.width, r.height, quality, stepped);
    crop = m.crop;
    if (m.size !== size) {
      size = m.size;
      S.flush();
      warm = false;
    }
    if (m.w === w && m.h === h) return false;
    ({ w, h } = m);
    canvas.width = w;
    canvas.height = h;
    return true;
  };

  let raf = 0, shown = false, last = -1, slow = 0, lastAt = 0, on = true, failed = false;
  let start = 0;

  const fail = (tooSlow = false) => {
    if (failed) return;
    failed = true;
    cancelAnimationFrame(raf);
    onFail(tooSlow);
  };
  const late = pacer();

  const tick = (now: number) => {
    raf = 0;
    if (!on || failed) return;
    if (shown && !resizing && late(now)) return fail(true);
    try {
      // Nothing is drawn until the programs have compiled. The first frame
      // is the film's first, as the picture under it is.
      if (S.G.ready()) {
        if (!shown) start = now;
        const frame = Math.floor(((now - start) / 1000) * 30) % LOOP;
        if (frame !== last) {
          // Frames that keep arriving late lower the resolution a step.
          // While the rings are still being drawn in, late is expected.
          if (warm && !resizing && lastAt && now - lastAt > 50) slow++;
          else slow = Math.max(0, slow - 1);
          lastAt = now;
          if (slow > 8 && quality > 0.5) {
            quality *= 0.8;
            slow = 0;
            fit();
          }
          last = frame;
          S.drawHero(frame / 30, size, crop, w, h);
          // The rings a loop needs are drawn as frames ask for them, and the
          // rest a couple a frame, so the first loop soon stops drawing any.
          if (!warm) warm = S.warm(size, 2);
          if (!shown) {
            shown = true;
            onReady();
          }
        }
      }
    } catch {
      fail();
      return;
    }
    raf = requestAnimationFrame(tick);
  };

  const run = (yes: boolean) => {
    on = yes && !document.hidden;
    lastAt = 0;
    if (on && !raf && !failed) raf = requestAnimationFrame(tick);
  };

  fit();
  // Off the screen, on another page or in a hidden tab, nothing is drawn and
  // nothing is timed.
  let visible = true;
  new IntersectionObserver((e) => {
    visible = e[0].isIntersecting;
    run(visible);
  }).observe(canvas);
  document.addEventListener("visibilitychange", () => run(visible));
  // The frame showing, drawn again now, before the page is painted.
  const redraw = () => {
    last = -1;
    if (!on || !shown || failed) return;
    try {
      last = Math.floor(((performance.now() - start) / 1000) * 30) % LOOP;
      S.drawHero(last / 30, size, crop, w, h);
    } catch {
      fail();
    }
  };
  let settle = 0;
  let lastW = canvas.clientWidth, lastH = canvas.clientHeight;
  new ResizeObserver(() => {
    // Put away on another page, it has no size, and keeps the one it had.
    if (!canvas.clientWidth || !canvas.clientHeight) return;
    if (canvas.clientWidth === lastW && canvas.clientHeight === lastH) return;
    lastW = canvas.clientWidth;
    lastH = canvas.clientHeight;
    // The canvas follows its box on every frame of a resize, so no frame is
    // ever stretched. The square changes only a step at a time meanwhile,
    // and most frames redo just the crop of the picture already drawn.
    resizing = true;
    if (fit(true)) redraw();
    clearTimeout(settle);
    settle = window.setTimeout(() => {
      resizing = false;
      lastAt = 0;
      if (fit()) redraw();
      // A new size of square is drawn on the next frame.
      else last = -1;
    }, 200);
  }).observe(canvas);
  canvas.addEventListener("webglcontextlost", (e) => {
    e.preventDefault();
    fail();
  });
  wakers.set(canvas, () => {
    visible = true;
    run(true);
  });
  run(true);
  return true;
}

// Brought back into view by a change of page.
export function wakeStella(canvas: HTMLCanvasElement) {
  wakers.get(canvas)?.();
}
