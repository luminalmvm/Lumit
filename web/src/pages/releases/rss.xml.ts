import rss from "@astrojs/rss";
import type { APIContext } from "astro";
import { releasesNewestFirst } from "../../scripts/releases";

export async function GET(context: APIContext) {
  const releases = await releasesNewestFirst();
  return rss({
    title: "Lumit releases",
    description: "Lumit changelog",
    site: context.site!,
    items: releases.map((release) => ({
      title: release.data.title,
      description: release.data.description,
      pubDate: release.data.date,
      link: `/releases/${release.id}`,
      // The loader has already turned the Markdown into HTML.
      content: release.rendered?.html,
    })),
  });
}
