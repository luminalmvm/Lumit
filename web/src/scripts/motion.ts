// The motion every page shares. Each piece looks for its own attribute and does
// nothing when it is not there, so a page opts in by marking an element:
//   data-reveal  arrives as it is scrolled to (the style is in global.css)
//   data-rise    the same without the blur, for what holds a backdrop-blurred panel
//   data-split   a heading whose words rise in one after another
//   data-spot    a card the pointer lights
//   data-tilt    a picture that leans toward the pointer
//   data-count   a number that counts up to itself, with data-to and data-dec
// A visitor who asks for less motion gets all of it already in place.
import { eachPage, until } from "./page";

const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
const fine = matchMedia("(hover: hover) and (pointer: fine)").matches;

// Words, each in a box that hides it until it has risen. Only text is touched,
// so a gradient word or a link inside the heading keeps its element.
function split(el: HTMLElement) {
  let i = 0;
  const walk = (node: Node) => {
    for (const child of Array.from(node.childNodes)) {
      if (child.nodeType === Node.TEXT_NODE) {
        const frag = document.createDocumentFragment();
        for (const part of (child.textContent ?? "").split(/(\s+)/)) {
          if (!part) continue;
          if (/^\s+$/.test(part)) {
            frag.append(" ");
            continue;
          }
          const w = document.createElement("span");
          w.className = "w";
          w.setAttribute("aria-hidden", "true");
          const inner = document.createElement("span");
          inner.style.setProperty("--wi", String(i++));
          inner.textContent = part;
          w.append(inner);
          frag.append(w);
        }
        child.replaceWith(frag);
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        walk(child);
      }
    }
  };
  el.setAttribute("aria-label", el.textContent?.trim() ?? "");
  walk(el);
  el.classList.add("ready");
}

function count(el: HTMLElement) {
  const to = Number(el.dataset.to ?? el.textContent);
  const dec = Number(el.dataset.dec ?? 0);
  if (calm || !Number.isFinite(to)) {
    el.textContent = to.toFixed(dec);
    return;
  }
  const start = performance.now();
  const run = (t: number) => {
    const k = Math.min(1, (t - start) / 1400);
    el.textContent = (to * (1 - Math.pow(1 - k, 4))).toFixed(dec);
    if (k < 1) requestAnimationFrame(run);
  };
  requestAnimationFrame(run);
}

eachPage((signal) => {
  const seen = until(
    signal,
    new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          const el = entry.target as HTMLElement;
          el.classList.add("shown");
          if (el.dataset.count !== undefined) count(el);
          seen.unobserve(el);
        }
      },
      { rootMargin: "0px 0px -8% 0px" },
    ),
  );
  for (const el of document.querySelectorAll<HTMLElement>("[data-split]")) {
    if (!calm) split(el);
  }
  for (const el of document.querySelectorAll<HTMLElement>("[data-reveal], [data-rise], [data-split], [data-count]")) {
    seen.observe(el);
  }
  if (fine && !calm) pointer();
});

// The light and the lean that follow the pointer, on this page's cards.
function pointer() {
  for (const el of document.querySelectorAll<HTMLElement>("[data-spot]")) {
    el.addEventListener("pointermove", (e) => {
      const r = el.getBoundingClientRect();
      el.style.setProperty("--mx", `${e.clientX - r.left}px`);
      el.style.setProperty("--my", `${e.clientY - r.top}px`);
    });
  }
  for (const el of document.querySelectorAll<HTMLElement>("[data-tilt]")) {
    const max = Number(el.dataset.tilt) || 5;
    el.style.transition = "transform 200ms var(--ease-out)";
    el.addEventListener("pointermove", (e) => {
      const r = el.getBoundingClientRect();
      const x = (e.clientX - r.left) / r.width - 0.5;
      const y = (e.clientY - r.top) / r.height - 0.5;
      el.style.transform = `perspective(1100px) rotateY(${x * max}deg) rotateX(${-y * max}deg)`;
    });
    el.addEventListener("pointerleave", () => {
      el.style.transform = "";
    });
  }
}
