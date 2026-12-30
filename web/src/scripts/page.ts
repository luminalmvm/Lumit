// The site changes pages without a full load (the ClientRouter in Base.astro),
// so a module runs once a visit, not once a page. `eachPage` runs a page's
// setup now, and again after each change of page. The signal it is handed is
// aborted just before the page is swapped out, so listeners on the window and
// loops that outlive the page can stop with it.
export function eachPage(setup: (signal: AbortSignal) => void) {
  let ctl = new AbortController();
  // A module first loaded by a change of page runs its setup when it loads,
  // after that change was swapped in, so only a swap it saw sets this.
  let swapped = false;
  document.addEventListener("astro:before-swap", () => ctl.abort());
  document.addEventListener("astro:after-swap", () => (swapped = true));
  document.addEventListener("astro:page-load", () => {
    if (!swapped) return;
    swapped = false;
    ctl = new AbortController();
    setup(ctl.signal);
  });
  setup(ctl.signal);
}

// There is no animation between pages, so the browser's view transition is
// skipped and the new page is shown as soon as it is in place.
document.addEventListener("astro:before-swap", (e) => {
  const vt = (e as Event & { viewTransition?: ViewTransition }).viewTransition;
  vt?.ready.catch(() => {});
  vt?.skipTransition();
});

// A video read into the new page before it was put in has given up on its
// source by then, and will not play. Each one is told to look again.
document.addEventListener("astro:after-swap", () => {
  for (const v of document.querySelectorAll("video")) {
    if (v.networkState === HTMLMediaElement.NETWORK_NO_SOURCE) v.load();
  }
});

// Called with the time of every frame a drawing makes, and true once it has
// kept under 20 a second for three seconds. A browser that puts the page
// together without the graphics card is that slow at any size. A drawing that
// has been stopped for a while is timed afresh.
export function pacer() {
  let since = 0, last = 0, frames = 0;
  return (now: number) => {
    if (now - last > 1000) (since = now), (frames = 0);
    last = now;
    frames++;
    if (now - since < 3000) return false;
    const slow = frames < 60;
    since = now;
    frames = 0;
    return slow;
  };
}

// The rest of the visit is then what the processor draws well (Base.astro).
export const goLight = () => document.documentElement.classList.add("software");
export const isLight = () => document.documentElement.classList.contains("software");

// Whatever page a visit starts on, its first ten seconds are timed.
addEventListener("load", () => {
  const late = pacer();
  const end = performance.now() + 10000;
  const step = (now: number) => {
    if (isLight() || now > end) return;
    if (late(now)) goLight();
    else requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}, { once: true });

// Stops an observer when the page it watches goes.
export function until<T extends { disconnect(): void }>(signal: AbortSignal, o: T): T {
  signal.addEventListener("abort", () => o.disconnect(), { once: true });
  return o;
}
