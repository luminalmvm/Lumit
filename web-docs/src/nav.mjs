import { existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const docs = new URL("./content/docs/", import.meta.url);

const onDisk = (slug) =>
  ["mdx", "md"].some((ext) => existsSync(fileURLToPath(new URL(`${slug}.${ext}`, docs))));

const pagesIn = (dir) =>
  readdirSync(fileURLToPath(new URL(`${dir}/`, docs)))
    .filter((file) => /\.mdx?$/.test(file) && !/^index\./.test(file))
    .map((file) => `${dir}/${file.replace(/\.mdx?$/, "")}`)
    .sort();

export const anchor = (label) =>
  label
    .toLowerCase()
    .replace(/[^\w\s-]/g, "")
    .replace(/\s/g, "-");

export const sections = [
  { id: "start", label: "Start here", link: "/start/install/" },
  { id: "tutorials", label: "Tutorials", link: "/tutorials/" },
  { id: "guides", label: "Guides", link: "/use/" },
  { id: "effects", label: "Effects", link: "/effects/" },
  { id: "reference", label: "Reference", link: "/reference/" },
  { id: "make", label: "Make", link: "/make/" },
];

export const subjects = [
  {
    label: "Projects and media",
    guides: ["projects", "backup", "importing", "image-sequences", "proxies", "compositions"],
    tutorials: ["after-effects-import", "use-it-in-another-project"],
  },
  {
    label: "Layers",
    guides: [
      "layers",
      "layer-groups",
      "transform",
      "blend-modes",
      "masks",
      "mattes",
      "layer-styles",
      "camera",
      "lens",
    ],
    tutorials: ["a-lens-for-the-comp", "depth-of-field-from-a-depth-pass", "depth-in-scene", "lens-scatter", "camera-move", "3d-model", "blender-camera"],
  },
  {
    label: "Animation",
    guides: ["keyframes", "graph-editor", "retime", "expressions", "markers"],
    tutorials: ["many-keyframes", "looping-keyframes", "speed-ramp", "speed-ramps-from-vegas"],
  },
  {
    label: "Cutting",
    guides: ["cutting", "sequence-layers", "multicam", "editing-by-transcript"],
    tutorials: ["cut-then-composite", "cut-to-the-beat", "transitions", "multicam-interview", "editing-by-transcript"],
  },
  {
    label: "Text, shapes and paint",
    guides: ["text", "captions", "shapes", "paint", "puppet", "graphics-templates"],
    tutorials: [
      "text-animators",
      "variable-font-axes",
      "keyed-text",
      "counting-number",
      "captions",
      "lower-thirds-from-a-spreadsheet",
      "shape-modifiers",
      "shape-morph",
      "gradients-on-the-canvas",
      "a-line-between-layers",
      "puppet",
    ],
  },
  {
    label: "Tracking and cut-outs",
    guides: ["tracking", "stabilising", "roto-brush"],
    tutorials: ["planar-track", "stabilise-a-shot", "roto-brush"],
  },
  {
    label: "Effects",
    guides: [
      "effects",
      "fx-console",
      "presets",
      "nodes",
      "node-graphs",
      "shaders",
      "particle-designer",
      "plugins",
    ],
    tutorials: [
      "node-graph",
      "node-graph-composition",
      "custom-shader",
      "mesh-warp",
      "tv-signal",
      "film-strip",
      "holographic-foil",
      "hologram-sticker",
      "particle-designer",
      "particle-sparks",
      "particle-smoke",
      "particle-camera",
      "particle-strands",
      "fire",
      "cloudy-sky",
    ],
  },
  {
    label: "Colour",
    guides: ["colour-management", "grading", "control-surfaces"],
    tutorials: ["grade-a-scene", "colour-palettes", "colour-chart", "3d-qualifier"],
  },
  {
    label: "Audio",
    guides: ["audio", "mixing", "audio-plugins"],
    tutorials: ["mixing-sound", "mix-a-dialogue-scene", "clean-up-a-noisy-shot"],
  },
  {
    label: "Export and sharing",
    guides: [
      "export",
      "lottie-and-svg",
      "remote-export",
      "review-links",
      "portfolio",
      "resolve-link",
    ],
    tutorials: ["export-several-files", "export-on-another-computer", "shared-project", "resolve-link"],
  },
  {
    label: "The application",
    guides: [
      "preview",
      "workspaces",
      "settings",
      "profiles",
      "library",
      "extensions",
      "addons",
      "scripts",
      "command-line",
    ],
    tutorials: ["customise"],
  },
];

const bySubject = (dir, key) => {
  const groups = subjects
    .map((subject) => ({
      label: subject.label,
      collapsed: true,
      items: subject[key].map((name) => `${dir}/${name}`).filter(onDisk),
    }))
    .filter((group) => group.items.length > 0);
  const placed = new Set(groups.flatMap((group) => group.items));
  const rest = pagesIn(dir).filter((slug) => !placed.has(slug));
  return rest.length > 0 ? [...groups, { label: "More", collapsed: true, items: rest }] : groups;
};

const inOrder = (dir, first) => {
  const named = first.map((name) => `${dir}/${name}`).filter(onDisk);
  return [...named, ...pagesIn(dir).filter((slug) => !named.includes(slug))];
};

const items = (effectCategories) => ({
  start: inOrder("start", ["install", "first-composition", "coming-from"]),
  tutorials: ["tutorials", ...bySubject("tutorials", "tutorials")],
  guides: ["use", ...bySubject("use", "guides")],
  effects: ["effects", ...effectCategories],
  reference: [
    "reference",
    ...inOrder("reference", ["shortcuts", "glossary", "troubleshooting", "expressions", "scripting"]),
    { label: "Panels", collapsed: true, autogenerate: { directory: "panels" } },
    { label: "How Lumit works", collapsed: true, autogenerate: { directory: "engine" } },
  ],
  make: [
    "make",
    ...inOrder("make", [
      "extensions",
      "themes",
      "icons",
      "lfx-effects",
      "ofx-plugins",
      "scripts",
      "mcp",
      "share",
    ]),
  ],
});

export const topics = (effectCategories) => {
  const lists = items(effectCategories);
  return sections.map((section) => ({
    id: section.id,
    label: section.label,
    link: section.link,
    items: lists[section.id],
  }));
};
