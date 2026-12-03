// The application's own gradient, for the website: the one the start-up splash
// draws, set moving on the page (the drawing is in field-core.ts). It is
// soft almost everywhere and changes sharply along one folded contour, which
// drifts, so it looks like a sheet of colour turning over. The colours are a
// ramp of five, darkest first.
//
// The page arrives with each field's first picture already behind its canvas
// (Field.astro), and the canvas draws the same picture over it, so nothing
// waits for this script to be seen.
//
// Each [data-field] canvas is drawn small and scaled up by the browser, which
// is what keeps it smooth and cheap. It moves while it is on screen, at most
// 30 times a second, and stands still for a visitor who asked for less motion.
// data-ramp names the colours, data-deep="above" turns the fold over, and
// data-loop is how many seconds one turn takes.

import { eachPage, until } from "./page";
import { draw, RAMPS } from "./field-core";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

eachPage((signal) => {
  for (const canvas of document.querySelectorAll<HTMLCanvasElement>("canvas[data-field]")) field(canvas, signal);
});

function field(canvas: HTMLCanvasElement, signal: AbortSignal) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const ramp = RAMPS[canvas.dataset.ramp ?? "pro"] ?? RAMPS.pro!;
  const deepBelow = canvas.dataset.deep !== "above";
  const loop = Number(canvas.dataset.loop) || 26;
  const offset = Number(canvas.dataset.phase) || 0;
  // A quarter of the size it is shown at, never under 120 across.
  const scale = Number(canvas.dataset.scale) || 4;
  let img: ImageData | null = null;
  const size = () => {
    const w = Math.max(120, Math.round(canvas.clientWidth / scale));
    const h = Math.max(60, Math.round(canvas.clientHeight / scale));
    if (canvas.width !== w || canvas.height !== h || !img) {
      canvas.width = w;
      canvas.height = h;
      img = ctx.createImageData(w, h);
    }
  };
  const paint = (seconds: number) => {
    size();
    draw(img!, (offset + seconds / loop) % 1, ramp, deepBelow);
    ctx.putImageData(img!, 0, 0);
  };
  if (calm) {
    paint(0);
    return;
  }
  let running = false;
  let last = 0;
  let start = 0;
  const frame = (now: number) => {
    if (!running) return;
    if (!start) start = now;
    if (now - last >= 33) {
      last = now;
      paint((now - start) / 1000);
    }
    requestAnimationFrame(frame);
  };
  until(
    signal,
    new IntersectionObserver((entries) => {
      const on = entries.some((e) => e.isIntersecting) && !document.hidden && !signal.aborted;
      if (on && !running) {
        running = true;
        requestAnimationFrame(frame);
      } else if (!on) running = false;
    }),
  ).observe(canvas);
  // The loop ends with its page.
  signal.addEventListener("abort", () => (running = false), { once: true });
  paint(0);
}
