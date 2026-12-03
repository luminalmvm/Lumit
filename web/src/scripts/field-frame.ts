// The first picture of a Field, drawn at build time (Field.astro) with the
// page's own drawing, as a small picture to inline. Kept by its colours, fold,
// phase and shape, so a page with several draws each one once.
import sharp from "sharp";
import { draw, RAMPS } from "./field-core";

const made = new Map<string, Promise<string>>();

export function firstFrame(ramp: string, deepBelow: boolean, phase: number, aspect: number): Promise<string> {
  const key = [ramp, deepBelow, phase, aspect].join();
  let url = made.get(key);
  if (!url) {
    // 160 across, as small as the canvas draws it.
    const width = 160, height = Math.max(1, Math.round(width / aspect));
    const img = { width, height, data: new Uint8ClampedArray(width * height * 4) };
    draw(img, phase % 1, RAMPS[ramp] ?? RAMPS.pro!, deepBelow);
    url = sharp(img.data, { raw: { width, height, channels: 4 } })
      .removeAlpha()
      // About 700 bytes, and within a step or two of the drawing: the canvas
      // draws over it before the difference could be seen.
      .webp({ quality: 92, smartSubsample: true, effort: 6 })
      .toBuffer()
      .then((b) => `data:image/webp;base64,${b.toString("base64")}`);
    made.set(key, url);
  }
  return url;
}
