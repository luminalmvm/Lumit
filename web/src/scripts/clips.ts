// A clip plays while it is on screen and stops when it is not, so a page of
// them costs what the ones in view cost. Nothing is fetched until a clip
// first comes into view. A visitor who has asked for less motion or to save
// data gets the pictures.
import { eachPage, until } from "./page";

const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;
eachPage((signal) => {
  const clips = document.querySelectorAll<HTMLVideoElement>("[data-clip]");
  if (!clips.length || saveData || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const seen = until(
    signal,
    new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const clip = entry.target as HTMLVideoElement;
          if (entry.isIntersecting) clip.play().catch(() => {});
          else clip.pause();
        }
      },
      { threshold: 0.35 },
    ),
  );
  for (const clip of clips) {
    clip.addEventListener("playing", () => clip.classList.add("playing"), { once: true });
    // One that opens on an empty frame says where to begin the first time.
    if (clip.dataset.from) clip.addEventListener("loadedmetadata", () => (clip.currentTime = Number(clip.dataset.from)), { once: true });
    seen.observe(clip);
  }
});
