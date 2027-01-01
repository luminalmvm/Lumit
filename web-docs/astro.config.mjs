// @ts-check
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import starlightSidebarTopics from "starlight-sidebar-topics";
import { topics } from "./src/nav.mjs";

// The effect categories come from the engine's own catalogue, so the sidebar can
// say "Blur & sharpen" where the folder on disk says "blur-sharpen". Read once,
// here, and skip any category that has no generated pages on disk yet.
const fxReference = JSON.parse(
  readFileSync(new URL("../crates/lumit-core/fx-reference.json", import.meta.url), "utf8"),
);
const docs = new URL("./src/content/docs/", import.meta.url);
const generated = readdirSync(new URL("effects/generate/", docs))
  .map((file) => `effects/generate/${file.replace(/\.mdx$/, "")}`)
  .sort();
const isTexture = (slug) =>
  readFileSync(new URL(`${slug}.mdx`, docs), "utf8").includes("is a **Textures** effect");
const shared = {
  generate: generated.filter((slug) => !isTexture(slug)),
  textures: generated.filter(isTexture),
};
const effectCategories = fxReference.categories
  .filter((c) => shared[c.slug] || existsSync(fileURLToPath(new URL(`effects/${c.slug}`, docs))))
  .map((c) => ({
    label: c.label,
    collapsed: true,
    ...(shared[c.slug]
      ? { items: shared[c.slug] }
      : { autogenerate: { directory: `effects/${c.slug}` } }),
  }));

// docs.lumitlab.com - its own Cloudflare Pages project so the subdomain is a real
// deployment target rather than a redirect. Shares the marketing site's palette.
export default defineConfig({
  site: "https://docs.lumitlab.com",
  redirects: {
    "/use/lfx-effects/": "/make/lfx-effects/",
    "/effects/utility/camera-track/": "/effects/utility/3d-camera-track/",
  },
  integrations: [
    starlight({
      title: "Lumit docs",
      description: "Documentation for Lumit, the native motion-graphics and compositing editor.",
      // The wordmark the main site's bar carries, drawn by src/components/Header.astro.
      logo: { src: "./src/assets/lumit-wordmark.svg", alt: "Lumit docs", replacesTitle: true },
      favicon: "/lumit-mark.svg",
      // The marketing site's two faces, shipped the same way it ships them
      // (web/src/layouts/Base.astro): the variable sans, and the variable mono
      // from a checked-in file. theme.css comes last so its tokens sit after
      // the @font-face rules that name them.
      customCss: [
        "@fontsource-variable/hanken-grotesk",
        "./src/styles/paper-mono.css",
        "./src/styles/theme.css",
      ],
      // A code block is a card: the card's corner and hairline here, and its
      // ground in theme.css, as Starlight sets that one after these. Dark only,
      // as the site is, or a phone in light mode gets light code colours.
      expressiveCode: {
        themes: ["starlight-dark"],
        styleOverrides: {
          borderRadius: "14px",
          borderColor: "var(--lm-line)",
          codeBackground: "var(--lm-ink-2)",
          frames: {
            editorBackground: "var(--lm-ink-2)",
            editorTabBarBackground: "var(--lm-ink-3)",
            editorActiveTabBackground: "var(--lm-ink-2)",
            editorTabBarBorderBottomColor: "var(--lm-line)",
            terminalBackground: "var(--lm-ink-2)",
            terminalTitlebarBackground: "var(--lm-ink-3)",
            terminalTitlebarBorderBottomColor: "var(--lm-line)",
            frameBoxShadowCssValue: "none",
          },
        },
      },
      head: [
        // Pieces marked `data-reveal` arrive as they are scrolled to, so they
        // start hidden, but only where motion is allowed and script runs.
        {
          tag: "script",
          content: `if(!matchMedia("(prefers-reduced-motion: reduce)").matches)document.documentElement.classList.add("anim")`,
        },
        // The before-and-after wipe on every effect page. Each figure carries a
        // range input across the picture; this clips the picture and moves the
        // handle to its value. A tap jumps there too, which iOS doesn't do.
        // Small enough to inline, and the figures degrade to an honest
        // half-and-half split if it never runs.
        {
          tag: "script",
          content: `addEventListener("DOMContentLoaded",function(){
document.querySelectorAll(".compare").forEach(function(c){
var r=c.querySelector(".compare__range"),a=c.querySelector(".compare__after"),h=c.querySelector(".compare__handle");if(!r||!a||!h)return;
var set=function(){a.style.clipPath="inset(0 0 0 "+r.value+"%)";h.style.transform="translateX("+r.value+"cqw)"};
r.addEventListener("input",set);
r.addEventListener("pointerdown",function(e){var b=r.getBoundingClientRect();r.value=(e.clientX-b.left)/b.width*100;set()});
set()})})`,
        },
        // The phone's bar in the page's own ground.
        { tag: "meta", attrs: { name: "theme-color", content: "#0b0c0e" } },
      ],
      // Git-based per-page dates, shown under the title by the PageTitle
      // override. CI must clone full history or every page shows deploy day.
      lastUpdated: true,
      components: {
        PageTitle: "./src/components/PageTitle.astro",
        // Emptied: one ramp, dark, so there is nothing for a theme picker to pick.
        ThemeSelect: "./src/components/ThemeSelect.astro",
        // The bar's places, at the foot of the menu on a phone.
        SocialIcons: "./src/components/SocialIcons.astro",
        // Every section's list, so the menu on a phone can swap them without
        // leaving the page. Takes the place of the topics plugin's own override.
        Sidebar: "./src/components/Sidebar.astro",
        Header: "./src/components/Header.astro",
        Footer: "./src/components/Footer.astro",
        Search: "./src/components/Search.astro",
      },
      editLink: {
        baseUrl: "https://github.com/luminalmvm/Lumit/edit/main/web-docs/",
      },
      // The manual is six sections, each with its own list (src/nav.mjs). There
      // is no `sidebar` option here on purpose - the plugin below owns it, and
      // Starlight refuses both at once.
      plugins: [
        // Has to come before the topics plugin, so its middleware runs first
        // and still sees the whole sidebar (src/fullSidebar.ts).
        {
          name: "lumit-full-sidebar",
          hooks: {
            "config:setup"({ addRouteMiddleware }) {
              addRouteMiddleware({ entrypoint: "./src/fullSidebar.ts", order: "pre" });
            },
          },
        },
        starlightSidebarTopics(topics(effectCategories), { topics: { start: ["/"] } }),
      ],
    }),
  ],
});
