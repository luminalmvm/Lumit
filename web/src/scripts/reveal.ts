// The first load of the home page comes up out of the dark from the star,
// the brightest point of the film: the glow catches, wavers twice, then
// swells until the whole page is clear. A sheet of the page's ground lies
// over everything with a soft hole in it, and only the hole changes
// (the rules are beside the gate's in global.css). It is taken away when it
// has played, so nothing is left above the page.

// Where the star stands in the film. These are the numbers the live film is
// framed with (stella/index.ts) and the placing the picture and the clip
// are given (Film.astro). If either changes, so must this.
const SQUARE = 1300;
const BAND = [1300, 730, 330];
const FOCUS = [362, 910];
const AIM = [0.21, 0.67];
const ZOOM = 1.12;

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

// The star in the window, in CSS pixels. The live film puts it where it is
// aimed unless the crop meets the side of the square. The picture and the
// clip are the band, covering the box from the foot, a little closer.
function star(wrap: HTMLElement, live: HTMLCanvasElement | null): [number, number] {
  const w = wrap.offsetWidth, h = wrap.offsetHeight;
  const a = w / Math.max(h, 1);
  const band = BAND[0] / BAND[1];
  let fx: number, fy: number;
  if (!live) {
    // Another film: to the right, clear of the words.
    [fx, fy] = [0.66, 0.5];
  } else if (live.classList.contains("playing")) {
    const cw = (a >= band ? BAND[0] : BAND[1] * a) / ZOOM;
    const ch = cw / a;
    const x = clamp(FOCUS[0] - AIM[0] * cw, 0, SQUARE - cw);
    const y = clamp(FOCUS[1] - AIM[1] * ch, 0, SQUARE - ch);
    fx = 1 - (FOCUS[0] - x) / cw;
    fy = (FOCUS[1] - y) / ch;
  } else {
    const rw = a >= band ? w : h * band;
    const rh = rw / band;
    const px = (w - rw) * 0.28 + (FOCUS[0] / BAND[0]) * rw;
    const py = h - rh + ((FOCUS[1] - BAND[2]) / BAND[1]) * rh;
    fx = (0.52 * w - ZOOM * (px - 0.52 * w)) / w;
    fy = (h + ZOOM * (py - h)) / h;
  }
  // The film's own scale and place are in its box as the window sees it.
  const r = wrap.getBoundingClientRect();
  return [r.left + fx * r.width, r.top + fy * r.height];
}

// Plays the reveal over the page. False when it is not to be played: less
// motion was asked for, the tab is hidden, the film is out of view, or the
// browser cannot draw the hole. The caller then fades the page up plainly.
export function reveal(wrap: HTMLElement, live: HTMLCanvasElement | null): boolean {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.hidden) return false;
  if (!window.CSS?.supports?.("color", "color-mix(in srgb, red, blue)")) return false;
  if (wrap.getBoundingClientRect().bottom <= 0) return false;

  const sheet = document.createElement("div");
  sheet.className = "reveal";
  sheet.setAttribute("aria-hidden", "true");
  const root = document.documentElement;
  const place = () => {
    const [x, y] = star(wrap, live);
    const sx = clamp(x, 0, innerWidth), sy = clamp(y, 0, innerHeight);
    root.style.setProperty("--star-x", `${((sx / innerWidth) * 100).toFixed(2)}%`);
    root.style.setProperty("--star-y", `${((sy / innerHeight) * 100).toFixed(2)}%`);
    // As far as the furthest corner, which the hole is measured in.
    sheet.style.setProperty("--reach", `${Math.round(Math.hypot(Math.max(sx, innerWidth - sx), Math.max(sy, innerHeight - sy)))}px`);
  };
  place();

  const ctl = new AbortController();
  const done = () => {
    ctl.abort();
    sheet.remove();
  };
  addEventListener("resize", place, { signal: ctl.signal });
  sheet.addEventListener("animationend", (e) => e.animationName === "reveal-swell" && done(), { signal: ctl.signal });
  // A hidden tab does not finish an animation in good time, so the sheet
  // goes at once, and after a moment's grace whatever happens.
  document.addEventListener("visibilitychange", done, { signal: ctl.signal });
  document.body.append(sheet);
  // The film's first frames hold the browser up for a moment while its
  // pictures are made, and anything played then is not seen. The sheet stays
  // shut until frames are coming evenly, or a second has gone.
  const from = performance.now();
  let last = 0, even = 0;
  const wait = (now: number) => {
    if (ctl.signal.aborted) return;
    even = last && now - last < 40 ? even + 1 : 0;
    last = now;
    if (even < 3 && now - from < 1000) return void requestAnimationFrame(wait);
    sheet.classList.add("go");
    setTimeout(done, 2400);
  };
  requestAnimationFrame(wait);
  return true;
}
