// @ts-check
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import starlightSidebarTopics from "starlight-sidebar-topics";

// The effect categories come from the engine's own catalogue, so the sidebar can
// say "Blur & sharpen" where the folder on disk says "blur-sharpen". Read once,
// here, and skip any category that has no generated pages on disk yet.
const fxReference = JSON.parse(
  readFileSync(new URL("../crates/lumit-core/fx-reference.json", import.meta.url), "utf8"),
);
const effectCategories = fxReference.categories
  .filter((c) =>
    existsSync(fileURLToPath(new URL(`./src/content/docs/effects/${c.slug}`, import.meta.url))),
  )
  .map((c) => ({
    label: c.label,
    collapsed: true,
    autogenerate: { directory: `effects/${c.slug}` },
  }));

// docs.lumitlab.com - its own Cloudflare Pages project so the subdomain is a real
// deployment target rather than a redirect. Shares the marketing site's palette.
export default defineConfig({
  site: "https://docs.lumitlab.com",
  redirects: { "/use/lfx-effects/": "/make/lfx-effects/" },
  integrations: [
    starlight({
      title: "Lumit docs",
      description: "Documentation for Lumit, the native motion-graphics and compositing editor.",
      // The wordmark the main site's bar carries. theme.css sets "Docs" beside it.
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
        styleOverrides: { borderRadius: "4px", borderColor: "var(--sl-color-hairline)" },
      },
      // The before-and-after wipe on every effect page. Each figure carries a
      // range input across the picture; this clips the picture and moves the
      // handle to its value. A tap jumps there too, which iOS doesn't do.
      // Small enough to inline, and the figures degrade to an honest
      // half-and-half split if it never runs.
      head: [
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
        LastUpdated: "./src/components/LastUpdated.astro",
        // Emptied: one ramp, dark, so there is nothing for a theme picker to pick.
        ThemeSelect: "./src/components/ThemeSelect.astro",
        // The bar's links, as words rather than icons.
        SocialIcons: "./src/components/SocialIcons.astro",
        // All three topics' lists, so a tab can swap them without leaving the
        // page. Takes the place of the topics plugin's own override.
        Sidebar: "./src/components/Sidebar.astro",
      },
      editLink: {
        baseUrl: "https://github.com/luminalmvm/Lumit/edit/main/web-docs/",
      },
      // The sidebar is split into three tabs across the top of the page, each
      // with its own list underneath. There is no `sidebar` option here on
      // purpose - the plugin below owns it, and Starlight refuses both at once.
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
        starlightSidebarTopics(
          [
            // Read in order, once: install it, learn the shape of a
            // composition, then the task-shaped walkthroughs underneath.
            {
              id: "tutorials",
              label: "Tutorials",
              link: "/start/install/",
              icon: "open-book",
              items: [
                { label: "Start here", autogenerate: { directory: "start" } },
                { label: "Going further", autogenerate: { directory: "tutorials" } },
              ],
            },
            // The working manual. Five groups roughly in the order a shot is
            // made, then one page per panel of the application.
            {
              label: "Guides",
              link: "/use/projects/",
              icon: "pencil",
              items: [
                {
                  label: "Using Lumit",
                  items: [
                    {
                      label: "Projects and media",
                      items: [
                        "use/projects",
                        "use/backup",
                        "use/importing",
                        "use/proxies",
                        "use/image-sequences",
                        "use/colour-management",
                        "use/compositions",
                        "use/export",
                        "use/lottie-and-svg",
                        "use/remote-export",
                        "use/review-links",
                        "use/portfolio",
                        "use/resolve-link",
                      ],
                    },
                    {
                      label: "Layers",
                      items: [
                        "use/layers",
                        "use/layer-groups",
                        "use/transform",
                        "use/blend-modes",
                        "use/masks",
                        "use/mattes",
                        "use/layer-styles",
                        "use/sequence-layers",
                        "use/cutting",
                        "use/editing-by-transcript",
                        "use/multicam",
                        "use/text",
                        "use/captions",
                        "use/shapes",
                        "use/paint",
                        "use/puppet",
                        "use/roto-brush",
                        "use/camera",
                        "use/tracking",
                        "use/stabilising",
                      ],
                    },
                    {
                      label: "Animation",
                      items: [
                        "use/keyframes",
                        "use/graph-editor",
                        "use/retime",
                        "use/expressions",
                        "use/markers",
                        "use/audio",
                        "use/mixing",
                      ],
                    },
                    {
                      label: "Effects",
                      items: [
                        "use/effects",
                        "use/grading",
                        "use/nodes",
                        "use/node-graphs",
                        "use/shaders",
                        "use/fx-console",
                        "use/presets",
                        "use/graphics-templates",
                        "use/plugins",
                        "use/audio-plugins",
                        "use/extensions",
                        "use/addons",
                      ],
                    },
                    {
                      label: "The application",
                      items: [
                        "use/preview",
                        "use/settings",
                        "use/control-surfaces",
                        "use/workspaces",
                        "use/profiles",
                        "use/library",
                        "use/scripts",
                        "use/command-line",
                      ],
                    },
                  ],
                },
                { label: "The panels", autogenerate: { directory: "panels" } },
              ],
            },
            // Look-up material: the effect catalogue, generated one page per
            // effect by scripts/gen-effect-pages.mjs, and the background reading.
            {
              label: "Reference",
              link: "/effects/",
              icon: "information",
              items: [
                {
                  label: "Effects",
                  items: [{ slug: "effects" }, ...effectCategories],
                },
                { label: "How Lumit works", autogenerate: { directory: "engine" } },
                { label: "Reference", autogenerate: { directory: "reference" } },
              ],
            },
            // Making things for Lumit: extensions, themes, icons, effects, scripts and packages.
            {
              id: "make",
              label: "Make",
              link: "/make/",
              icon: "puzzle",
              items: [
                "make",
                "make/extensions",
                "make/themes",
                "make/icons",
                "make/lfx-effects",
                "make/ofx-plugins",
                "make/scripts",
                "make/mcp",
                "make/share",
              ],
            },
          ],
          // The site root is a landing page; it sits under the Tutorials topic
          // so it carries the same sidebar and topic tabs as every other page.
          { topics: { tutorials: ["/"] } },
        ),
      ],
    }),
  ],
});
