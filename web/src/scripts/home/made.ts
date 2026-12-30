// The projects cut together on the home page (Made.astro). Two video elements
// take turns: one plays while the other has the next clip ready at its first
// frame, so a cut lands without a gap.
import { eachPage, until } from "../page";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;

eachPage((signal) => {
  const root = document.querySelector<HTMLElement>("[data-made]");
  if (!root) return;
  const LENGTH = Number(root.dataset.length);
  const q = <T extends HTMLElement>(s: string) => root.querySelector<T>(s)!;
  const poster = q<HTMLImageElement>("[data-poster]:not(button)");
  let [front, back] = [...root.querySelectorAll("video")];
  const pieces = [...root.querySelectorAll<HTMLButtonElement>("[data-slug]")];
  const track = q("[data-track]");
  const head = q("[data-head]");
  const play = q("[data-play]");
  const name = q("[data-name]:not(button)");
  const by = q("[data-by]:not(button)");
  const get = q<HTMLAnchorElement>("[data-get]");

  let at = -1; // the clip on the screen
  let into = 0; // how far into it, in seconds
  let wants = !calm && !saveData;
  let seen = false;
  let dragging = false;
  let frame = 0;

  const from = (i: number) => Number(pieces[i].dataset.from);
  const ready = (v: HTMLVideoElement, i: number, t = 0) => {
    const src = pieces[i].dataset.src!;
    if (v.dataset.at !== String(i)) {
      v.dataset.at = String(i);
      v.preload = "auto";
      v.src = src;
    }
    v.currentTime = from(i) + t;
  };
  const place = () => {
    head.style.transform = `translateX(${((Math.max(0, at) + into / LENGTH) / pieces.length) * 100}%)`;
  };
  const label = (i: number) => {
    if (i === at) return;
    at = i;
    const d = pieces[i].dataset;
    pieces.forEach((p, k) => p.classList.toggle("on", k === i));
    name.textContent = d.name!;
    by.textContent = d.by!;
    get.href = `/projects#${d.slug}`;
    poster.src = d.poster!;
  };
  const running = () => wants && seen && !dragging;
  const next = () => (at + 1) % pieces.length;

  // To a clip, at a time in it. The one waiting is used if it is the right one.
  const go = (i: number, t = 0) => {
    const same = i === at && front.dataset.at === String(i);
    label(i);
    into = t;
    place();
    if (same) {
      front.currentTime = from(i) + t;
    } else {
      front.pause();
      front.classList.remove("on");
      [front, back] = [back, front];
      if (front.dataset.at !== String(i) || t) ready(front, i, t);
      const v = front;
      // The picture stands in until the clip has a frame to show.
      const on = () => v === front && v.classList.add("on");
      if (v.readyState >= 2 && !v.seeking) on();
      else v.addEventListener(v.seeking || t ? "seeked" : "loadeddata", on, { once: true });
    }
    if (running()) front.play().catch(() => {});
    if (!dragging && !saveData) ready(back, next());
  };
  const loop = () => {
    frame = 0;
    if (!running()) return;
    if (!front.seeking && front.dataset.at === String(at)) into = Math.max(0, front.currentTime - from(at));
    if (into >= LENGTH || front.ended) go(next());
    place();
    frame = requestAnimationFrame(loop);
  };
  const settle = () => {
    play.setAttribute("aria-pressed", String(wants));
    play.setAttribute("aria-label", wants ? "Pause" : "Play");
    if (running()) {
      if (front.dataset.at !== String(at)) go(Math.max(0, at), into);
      else front.play().catch(() => {});
      if (!frame) frame = requestAnimationFrame(loop);
    } else {
      front.pause();
    }
  };
  play.addEventListener("click", () => ((wants = !wants), settle()));

  // ---- the track ----
  let last = 0;
  const scrub = (e: PointerEvent, now = false) => {
    const r = track.getBoundingClientRect();
    const f = Math.min(pieces.length - 0.001, Math.max(0, ((e.clientX - r.left) / r.width) * pieces.length));
    const i = Math.floor(f);
    const t = (f - i) * LENGTH;
    // A clip is only fetched once the hand has slowed on it.
    if (now || i === at || e.timeStamp - last > 120) {
      last = e.timeStamp;
      go(i, t);
    } else {
      into = t + (i - at) * LENGTH;
      place();
    }
  };
  track.addEventListener("pointerdown", (e) => {
    if (e.button) return;
    dragging = true;
    track.setPointerCapture(e.pointerId);
    front.pause();
    scrub(e, true);
  });
  track.addEventListener("pointermove", (e) => dragging && scrub(e));
  track.addEventListener("pointerup", (e) => {
    if (!dragging) return;
    scrub(e, true);
    dragging = false;
    settle();
  });
  track.addEventListener("pointercancel", () => ((dragging = false), settle()));
  // Only the keyboard's press: the pointer's has been dealt with.
  pieces.forEach((p, i) => p.addEventListener("click", (e) => e.detail === 0 && (go(i), settle())));

  until(
    signal,
    new IntersectionObserver(
      ([e]) => {
        seen = e.isIntersecting;
        settle();
      },
      { threshold: 0.3 },
    ),
  ).observe(q("[data-screen]"));
  signal.addEventListener("abort", () => cancelAnimationFrame(frame), { once: true });
  label(0);
  place();
});
