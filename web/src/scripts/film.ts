// The film behind the home page (Film.astro). Stella is drawn live from the
// project where the browser can, and the clip is kept for where it cannot and
// for any other project.
// The film is carried from page to page, put away on the others, so coming
// back to the home page finds it already drawn and still running. On another
// page the renderer is made ahead, when the browser is idle, so the home
// page does not wait for it the first time either.
import { eachPage, goLight, isLight } from "./page";
import { reveal } from "./reveal";

type Renderer = typeof import("./stella/index");
let renderer: Promise<Renderer> | null = null;
const load = () => (renderer ??= import("./stella/index"));

const root = document.documentElement;
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;
// A phone keeps the clip: its graphics chip would not keep up.
const wide = () => matchMedia("(min-width: 761px)").matches;
// Nor would a browser drawing without one (html.software, Base.astro).
const canDraw = () => !still && !saveData && wide() && !isLight() && "WebGL2RenderingContext" in window;
// Set once the live film has failed on this visit. The clip stands in.
let broken = false;
// How the page now showing was reached. Back and forward put the scroll
// back where it was, so a link's place is not followed then.
let traverse = false;
document.addEventListener("astro:before-swap", (e) => {
  traverse = (e as Event & { navigationType?: string }).navigationType === "traverse";
});
// Back on the home page, the film draws its next frame straight away.
document.addEventListener("astro:after-swap", () => {
  const live = document.querySelector<HTMLCanvasElement>(".stage [data-live]");
  if (live && renderer) renderer.then((m) => m.wakeStella(live)).catch(() => {});
});

eachPage((signal) => {
  const wrap = document.querySelector<HTMLElement>(".film");
  const film = wrap?.querySelector<HTMLVideoElement>("[data-film]");
  const live = wrap?.querySelector<HTMLCanvasElement>("[data-live]");
  if (!wrap || !film) return;
  if (wrap.closest(".stage")) home(wrap, film, live ?? null, signal);
  else away(film, live ?? null, signal);
});

// Another page: the clip stops, and the renderer is made once the page has
// loaded and the browser has nothing else to do.
function away(film: HTMLVideoElement, live: HTMLCanvasElement | null, signal: AbortSignal) {
  film.pause();
  if (!live || broken || !canDraw()) return;
  const idle = () => {
    const ric = window.requestIdleCallback ?? ((f: () => void) => window.setTimeout(f, 300));
    const id = ric(() => {
      if (signal.aborted || document.hidden) return;
      load()
        .then((m) => {
          if (!signal.aborted && !document.hidden) m.prepareStella(live);
        })
        .catch(() => {});
    }, { timeout: 5000 });
    signal.addEventListener("abort", () => (window.cancelIdleCallback ?? clearTimeout)(id), { once: true });
  };
  if (document.readyState === "complete") idle();
  else addEventListener("load", idle, { once: true, signal });
}

// A link to a place further down (the footer's Roadmap) is followed again
// once the page holds its final shape. Parts further down are drawn as they
// come near, and their heights settle then, so it is followed until it stays put.
function follow() {
  const target = location.hash.length > 1 ? document.querySelector(location.hash) : null;
  if (!target) return;
  const want = parseFloat(getComputedStyle(target).scrollMarginTop) || 0;
  let tries = 0;
  const step = () => {
    const off = target.getBoundingClientRect().top - want;
    if (Math.abs(off) > 2 && tries++ < 10) {
      scrollBy({ top: off, behavior: "instant" as ScrollBehavior });
      setTimeout(step, 150);
    }
  };
  setTimeout(step, 250);
}

function home(wrap: HTMLElement, film: HTMLVideoElement, live: HTMLCanvasElement | null, signal: AbortSignal) {
  // On the first page of a visit nothing shows until the film can be seen
  // moving and the fonts are in. Then the page comes up as one piece. If
  // something stalls it comes up anyway after four seconds. Coming back to
  // the page later, it is shown at once.
  let filmReady: () => void = () => {};
  if (root.classList.contains("gate")) {
    let lifted = false;
    // With the film ready the page is drawn out of the dark from the star
    // (reveal.ts). Where that is not played, and when the wait ran out, it
    // fades up plainly.
    const lift = (plain = false) => {
      if (lifted) return;
      lifted = true;
      requestAnimationFrame(() => {
        root.classList.remove("gate");
        if (plain || !reveal(wrap, live)) {
          root.classList.add("gate-lifting");
          setTimeout(() => root.classList.remove("gate-lifting"), 700);
        }
        dispatchEvent(new Event("stage:ready"));
        follow();
      });
    };
    const filmIsReady = new Promise<void>((r) => (filmReady = r));
    const settled = document.fonts.ready.then(() => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
    Promise.all([filmIsReady, settled]).then(() => lift());
    setTimeout(() => lift(true), 4000);
  } else if (!traverse) {
    follow();
  }

  // The picture is the film for a visitor who asked for less motion or to
  // save data, and where the browser won't play the clip by itself: ready
  // once it has been decoded.
  const picture = () => {
    const poster = wrap.querySelector<HTMLImageElement>("img");
    (poster?.decode ? poster.decode() : Promise.resolve()).catch(() => {}).then(() => filmReady());
  };
  if (still || saveData) {
    film.pause();
    picture();
    return;
  }

  // The clip, only fetched when it is the one shown.
  let clip = false;
  const playClip = () => {
    clip = true;
    // Once, before it is first fetched.
    if (film.dataset.tall && matchMedia("(max-width: 760px) and (max-aspect-ratio: 1/1)").matches) film.src = film.dataset.tall;
    delete film.dataset.tall;
    film.play().catch(picture);
  };
  if (film.classList.contains("playing")) filmReady();
  else film.addEventListener("playing", () => (film.classList.add("playing"), filmReady()), { once: true, signal });

  if (live?.classList.contains("playing")) {
    // Back from another page: still drawn, and drawing again as it is seen.
    filmReady();
  } else if (!live || broken || !canDraw()) {
    playClip();
  } else {
    load()
      .then((m) => {
        const drawn = m.mountStella(
          live,
          () => {
            live.classList.add("playing");
            filmReady();
          },
          (slow) => {
            broken = true;
            if (slow) goLight();
            live.classList.remove("playing");
            if (live.closest(".stage")) playClip();
          },
        );
        if (!drawn) {
          broken = true;
          playClip();
        }
      })
      .catch(playClip);
  }

  // The film settles and drifts up as the page leaves it. The clip stops
  // once it is off the screen.
  let frame = 0;
  const place = () => {
    frame = 0;
    const k = Math.min(1, scrollY / innerHeight);
    wrap.style.setProperty("--s", String(1.06 - k * 0.06));
    wrap.style.setProperty("--y", `${k * 8}%`);
    if (k >= 1) film.pause();
    else if (film.paused && clip) film.play().catch(() => {});
  };
  place();
  addEventListener(
    "scroll",
    () => {
      if (!frame) frame = requestAnimationFrame(place);
    },
    { passive: true, signal },
  );
  signal.addEventListener("abort", () => cancelAnimationFrame(frame), { once: true });
}
