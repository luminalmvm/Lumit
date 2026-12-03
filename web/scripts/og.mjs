// Rasterise the social card: src/assets/og.svg over a frame of Stella in, public/og.png out.
// Run with `npm run og` after editing the SVG. The PNG is checked in, so a build never
// depends on this having been run.
import { fileURLToPath } from "node:url";
import sharp from "sharp";

const svg = fileURLToPath(new URL("../src/assets/og.svg", import.meta.url));
const film = fileURLToPath(new URL("../src/assets/projects/stella.png", import.meta.url));
const png = fileURLToPath(new URL("../public/og.png", import.meta.url));

const ground = await sharp(film).resize(1200, 630, { fit: "cover", position: "centre" }).modulate({ brightness: 0.62 }).toBuffer();
const card = await sharp(svg).resize(1200, 630).png().toBuffer();
await sharp(ground).composite([{ input: card }]).png({ compressionLevel: 9, palette: true, quality: 82, dither: 1 }).toFile(png);
console.log("wrote public/og.png");
