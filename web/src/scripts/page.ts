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

// Stops an observer when the page it watches goes.
export function until<T extends { disconnect(): void }>(signal: AbortSignal, o: T): T {
  signal.addEventListener("abort", () => o.disconnect(), { once: true });
  return o;
}
