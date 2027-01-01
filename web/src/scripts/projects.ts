import { statSync } from "node:fs";
import { resolve } from "node:path";

// The projects the site shows, to be had as files.
// Each one has its project in public/projects, and in src/assets/projects a
// clip of it playing and one frame of it, which is what stands there until
// the clip has loaded. `from` is where the home page starts each clip.
import solsticeShot from "../assets/projects/solstice.png";
import solsticeClip from "../assets/projects/solstice.mp4";
import irisShot from "../assets/projects/iris.png";
import irisClip from "../assets/projects/iris.mp4";
import lumaKeyShot from "../assets/projects/luma-key.png";
import lumaKeyClip from "../assets/projects/luma-key.mp4";
import stackShot from "../assets/projects/stack.png";
import stackClip from "../assets/projects/stack.mp4";
import pulseShot from "../assets/projects/pulse.png";
import pulseClip from "../assets/projects/pulse.mp4";
import morphShot from "../assets/projects/morph.png";
import morphClip from "../assets/projects/morph.mp4";
import floodShot from "../assets/projects/flood-the-grid.png";
import floodClip from "../assets/projects/flood-the-grid.mp4";
import decodeShot from "../assets/projects/decode.png";
import decodeClip from "../assets/projects/decode.mp4";
import booleansShot from "../assets/projects/booleans.png";
import booleansClip from "../assets/projects/booleans.mp4";
import stellaShot from "../assets/projects/stella.png";
import stellaClip from "../assets/projects/stella.mp4";
// Four frames of the part the home page plays, side by side.
import solsticeStrip from "../assets/strips/solstice.webp";
import irisStrip from "../assets/strips/iris.webp";
import lumaKeyStrip from "../assets/strips/luma-key.webp";
import stackStrip from "../assets/strips/stack.webp";
import pulseStrip from "../assets/strips/pulse.webp";
import morphStrip from "../assets/strips/morph.webp";
import floodStrip from "../assets/strips/flood-the-grid.webp";
import decodeStrip from "../assets/strips/decode.webp";
import booleansStrip from "../assets/strips/booleans.webp";
import stellaStrip from "../assets/strips/stella.webp";

// A file's size is read off the file, from web/, which is where both
// `astro dev` and `astro build` are run.
const file = (slug: string) => {
  const kb = statSync(resolve(process.cwd(), "public/projects", `${slug}.lum`)).size / 1024;
  return { href: `/projects/${slug}.lum`, size: `${Math.round(kb)} KB` };
};

// The fonts are all free ones. A project opened without its fonts is set in
// Inter, so each card says which to install and where they are.
const font = (name: string) => ({
  name,
  href: `https://fonts.google.com/specimen/${name.replaceAll(" ", "+")}`,
});

// The project the home page opens on, filling the window, with its name and its
// maker's under it. Change this to give another its turn. Stella is drawn live
// there and any other is its clip, so give it one that stands up to being that
// large.
export const featured = "stella";

export const projects = [
  {
    slug: "solstice",
    shot: solsticeShot,
    clip: solsticeClip,
    strip: solsticeStrip,
    from: 1.8,
    name: "Solstice",
    tag: "Light and glow",
    p: "Two cameras, 3D layers, and particles.",
    alt: "Cream and amber rays bursting from a bright point over a deep blue night sky",
    layers: 44,
    fonts: [font("Cinzel"), font("Lora")],
    c: "amber",
  },
  {
    slug: "iris",
    shot: irisShot,
    clip: irisClip,
    strip: irisStrip,
    from: 5.2,
    name: "Iris",
    tag: "Effects and a shader",
    p: "A kaleidoscope from a custom shader and a repeater.",
    alt: "A spiral of small bright eyes turning round a pink light on a dark violet ground",
    layers: 30,
    fonts: [font("Abril Fatface"), font("Raleway"), font("Playfair Display")],
    c: "magenta",
  },
  {
    slug: "luma-key",
    shot: lumaKeyShot,
    clip: lumaKeyClip,
    strip: lumaKeyStrip,
    from: 2.6,
    name: "Luma Key",
    tag: "Isometric",
    p: "An island built with the points effects.",
    alt: "An isometric film studio lot on a floating island, with its name lying on the ground beside it",
    layers: 55,
    fonts: [font("Oswald"), font("Lora")],
    c: "indigo",
  },
  {
    slug: "stack",
    shot: stackShot,
    clip: stackClip,
    strip: stackStrip,
    from: 1.6,
    name: "Stack",
    tag: "Type and blend modes",
    p: "Blend modes, track mattes, and depth of field.",
    alt: "The words Stack, Blend, Matte and Depth in black on overlapping indigo, mint, amber and coral bands",
    layers: 40,
    fonts: [font("Montserrat"), font("IBM Plex Mono")],
    c: "mint",
  },
  {
    slug: "pulse",
    shot: pulseShot,
    clip: pulseClip,
    strip: pulseStrip,
    from: 1.8,
    name: "Pulse",
    tag: "Interface motion",
    p: "One camera move, glow, and expressions.",
    alt: "A music player card seen at an angle in the dark, with a level meter and a volume dial reading 82",
    layers: 85,
    fonts: [font("Montserrat"), font("IBM Plex Mono")],
    c: "azure",
  },
  {
    slug: "morph",
    shot: morphShot,
    clip: morphClip,
    strip: morphStrip,
    from: 3.4,
    name: "Morph",
    tag: "Shape morph",
    p: "One shape morphed through seven pictures.",
    alt: "A white soundwave of rounded bars on an indigo ground",
    layers: 53,
    fonts: [font("Nunito")],
    c: "coral",
  },
  {
    slug: "flood-the-grid",
    shot: floodShot,
    clip: floodClip,
    strip: floodStrip,
    from: 3.5,
    name: "Flood the Grid",
    tag: "Type fill",
    p: "Shapes cut through rows of type.",
    alt: "Rows of the words Flood the Grid in black on cream, framed by small captions, with the words set in coral inside a black diamond tilted across the middle",
    seconds: 14,
    layers: 27,
    fonts: [font("Bebas Neue"), font("IBM Plex Mono")],
    credit: [
      { name: "andrea68", href: "https://www.youtube.com/channel/UCwXmbsHBQeg9gMWYX3pAO3Q" },
      { pre: ", after ", name: "Submesh Boolean by Tim Klinke", href: "https://scenery.io/scenes/submesh-boolean-sXzoRIUKUVW/" },
    ],
    c: "violet",
  },
  {
    slug: "decode",
    shot: decodeShot,
    clip: decodeClip,
    strip: decodeStrip,
    from: 0,
    name: "Decode",
    tag: "Drivers and points",
    p: "Characters scramble and settle as rings pass.",
    alt: "The word Decode spelt in small white characters on a deep blue ground, some turned and coloured where a ring is passing",
    layers: 8,
    fonts: [font("Bebas Neue"), font("IBM Plex Mono")],
    credit: [{ name: "andrea68", href: "https://www.youtube.com/channel/UCwXmbsHBQeg9gMWYX3pAO3Q" }],
    c: "teal",
  },
  {
    slug: "booleans",
    shot: booleansShot,
    clip: booleansClip,
    strip: booleansStrip,
    from: 0.6,
    name: "Booleans",
    tag: "Boolean cuts",
    p: "Bars cloned along a path cut a square.",
    alt: "Black rounded shapes cut apart by thin orange gaps into a hexagon and triangles, on an orange ground",
    layers: 5,
    fonts: [],
    credit: [
      { name: "andrea68", href: "https://www.youtube.com/channel/UCwXmbsHBQeg9gMWYX3pAO3Q" },
      { pre: ", after ", name: "BooleanExplore by Fafamotion", href: "https://scenery.io/scenes/booleanexplore-6IelD2qFWLV/" },
    ],
    c: "coral",
  },
  {
    slug: "stella",
    shot: stellaShot,
    clip: stellaClip,
    strip: stellaStrip,
    from: 0,
    name: "Stella",
    tag: "Time loop and displacement",
    p: "A star trailing colour through looped shockwaves.",
    alt: "A white star at the foot of a fan of cyan, pink and yellow light, over dark blue bands under a fine dot screen",
    seconds: 8,
    layers: 43,
    fonts: [],
    credit: [
      { name: "andrea68", href: "https://www.youtube.com/channel/UCwXmbsHBQeg9gMWYX3pAO3Q" },
      { pre: ", after ", name: "SeterMD" },
    ],
    c: "azure",
  },
]
  .map((project) => ({ ...project, file: file(project.slug) }))
  // The one the site opens on leads.
  .sort((a, b) => Number(b.slug === featured) - Number(a.slug === featured));
