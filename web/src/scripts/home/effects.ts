// The effects on the home page (Effects.astro). Every clip is the same length
// and turns its effect up over the first part, holds it, and turns it down
// again, so where a clip is says where the control is, and the other way about.
import { eachPage, isLight, until } from "../page";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const narrow = matchMedia("(max-width: 760px)");
const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;

// How the clips were filmed: 126 frames, and the parts of them spent turning.
const LONG = 4.2;
const UP = 0.27;
const DOWN = 0.76;
const END = 0.984;
const ease = (from: number, to: number, x: number) => {
  const t = Math.min(1, Math.max(0, (x - from) / (to - from)));
  return t * t * (3 - 2 * t);
};
const turned = (time: number) => ease(0, UP, time / LONG) * (1 - ease(DOWN, END, time / LONG));
const timeAt = (turn: number) => (0.5 - Math.sin(Math.asin(1 - 2 * turn) / 3)) * UP * LONG;

type Effect = { control: string; from: number; to: number; unit: string; places: number; src: string; small: string };

eachPage((signal) => {
  const root = document.querySelector<HTMLElement>("[data-fx]");
  if (!root) return;
  const pic = root.querySelector<HTMLElement>("[data-pic]")!;
  let [front, back] = [...pic.querySelectorAll("video")];
  const names = [...root.querySelectorAll<HTMLButtonElement>("[data-effect]")];
  const list = root.querySelector<HTMLElement>(".names")!;
  const effects = names.map((n) => JSON.parse(n.dataset.effect!) as Effect);
  const range = root.querySelector<HTMLInputElement>("[data-range]")!;
  const control = root.querySelector<HTMLElement>("[data-control-name]")!;
  const value = root.querySelector<HTMLElement>("[data-value]")!;

  let on = 0; // the effect asked for
  let shown = -1; // the one on screen
  let picked = false; // by the visitor, so it stays until they scroll away
  let held: number | null = null; // what the visitor has the control at
  let rest = 0; // the timer that lets go of it
  let frame = 0;
  let seen = false;

  const say = () => {
    const e = effects[on];
    const a = held ?? turned(front.currentTime);
    control.textContent = e.control;
    value.textContent = (e.from + (e.to - e.from) * a).toFixed(e.places) + e.unit;
    range.value = String(a);
  };
  const play = () => {
    if (seen && held === null && !calm && !saveData) front.play().catch(() => {});
    else front.pause();
  };
  // A clip is moved on only once it has got to where it was last sent.
  const seek = () => {
    if (held === null || shown < 0 || front.seeking) return;
    const to = timeAt(held);
    if (Math.abs(front.currentTime - to) > 0.01) front.currentTime = to;
  };
  const step = () => {
    frame = 0;
    if (!seen) return;
    seek();
    say();
    // The next one is fetched while this one is held, and starts as it ends.
    if (!picked && shown === on && held === null && front.currentTime > UP * LONG) load(back, (on + 1) % effects.length);
    if (!calm || held !== null) frame = requestAnimationFrame(step);
  };
  const wake = () => {
    if (!frame) frame = requestAnimationFrame(step);
  };

  const load = (v: HTMLVideoElement, i: number) => {
    if (v.dataset.i === String(i)) return;
    v.dataset.i = String(i);
    v.src = isLight() || narrow.matches ? effects[i].small : effects[i].src;
    v.preload = "auto";
    v.load();
  };
  // Puts an effect on screen from `at`, once its picture is there to show.
  const show = (i: number, at: number) => {
    on = i;
    names.forEach((n, k) => n.setAttribute("aria-pressed", String(k === i)));
    // On a phone the names are a row that runs off the side, so it follows.
    if (list.scrollWidth > list.clientWidth) {
      const item = names[i].parentElement!;
      const left = item.offsetLeft - list.offsetLeft - (list.clientWidth - item.offsetWidth) / 2;
      list.scrollTo({ left, behavior: calm ? "auto" : "smooth" });
    }
    const v = back;
    load(v, i);
    const swap = () => {
      if (signal.aborted || on !== i || v !== back || v.dataset.i !== String(i)) return;
      [front, back] = [v, front];
      back.className = shown < 0 ? "" : "off";
      front.className = "on";
      front.addEventListener("animationend", () => v === front && (back.className = ""), { once: true });
      back.pause();
      shown = i;
      front.loop = picked;
      root.classList.add("live");
      play();
      wake();
    };
    const go = () => {
      if (on !== i || v !== back) return;
      const t = Math.min(at, LONG - 0.05);
      if (Math.abs(v.currentTime - t) < 0.01) return swap();
      v.addEventListener("seeked", swap, { once: true });
      v.currentTime = t;
    };
    if (v.readyState >= 2) go();
    else v.addEventListener("loadeddata", go, { once: true });
    wake();
  };

  const pick = (i: number) => {
    picked = true;
    front.loop = true;
    if (i === on && shown === i) return;
    // At the same place in the clip, or where the effect is plain to see.
    const t = front.currentTime / LONG;
    show(i, held !== null ? timeAt(held) : LONG * (!calm && t > UP && t < 0.62 ? t : UP));
  };
  // Scrolling moves the page under a still mouse, which is not the visitor choosing.
  const still = (e: PointerEvent) => e.pointerType === "mouse" && !e.movementX && !e.movementY;
  let over = 0;
  names.forEach((n, i) => {
    n.addEventListener("click", () => pick(i));
    n.addEventListener("focus", () => pick(i));
    // Not every name the pointer goes by on its way to another.
    n.addEventListener("pointermove", (e) => {
      if (e.pointerType === "mouse" && !still(e) && !over) over = window.setTimeout(pick, 90, i);
    });
    n.addEventListener("pointerleave", () => {
      clearTimeout(over);
      over = 0;
    });
  });
  for (const v of [front, back]) {
    v.addEventListener("ended", () => {
      if (v !== front || held !== null) return;
      if (picked) return void ((v.currentTime = 0), play());
      show((on + 1) % effects.length, 0);
    });
    v.addEventListener("seeked", () => v === front && held !== null && wake());
  }

  const letGo = () => {
    clearTimeout(rest);
    if (held === null) return;
    held = null;
    play();
    wake();
  };
  const hold = (a: number) => {
    held = Math.min(1, Math.max(0, a));
    front.pause();
    wake();
    clearTimeout(rest);
    if (!calm && !saveData) rest = window.setTimeout(letGo, 1400);
  };
  range.addEventListener("input", () => hold(Number(range.value)));
  // Across the picture is the control's whole travel.
  const across = (e: PointerEvent) => {
    if (shown < 0) return;
    const r = pic.getBoundingClientRect();
    const from = r.width > 760 ? 0.34 : 0.05;
    const a = ((e.clientX - r.left) / r.width - from) / (0.95 - from);
    // Beside the names it is not on the picture yet.
    if (a < -0.05) letGo();
    else hold(a);
  };
  pic.addEventListener("pointermove", (e) => still(e) || across(e));
  pic.addEventListener("pointerdown", across);
  if (!calm) pic.addEventListener("pointerleave", letGo);

  // Nothing is fetched until the section is close. The picture already there is
  // the first clip's own, so it starts from it.
  const near = until(
    signal,
    new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return;
        near.disconnect();
        if (!saveData) show(0, UP * LONG);
      },
      { rootMargin: "700px 0px" },
    ),
  );
  near.observe(root);
  until(
    signal,
    new IntersectionObserver(([e]) => {
      seen = e.isIntersecting;
      // Scrolled past: a choice made here is let go, so it moves on by itself again.
      if (!seen) picked = front.loop = false;
      if (shown >= 0) play();
      if (seen) wake();
    }),
  ).observe(root);
  signal.addEventListener(
    "abort",
    () => {
      cancelAnimationFrame(frame);
      clearTimeout(rest);
      clearTimeout(over);
      front.pause();
      back.pause();
    },
    { once: true },
  );
});
