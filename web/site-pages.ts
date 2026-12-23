/**
 * The static pages beside the app, for readers and search engines that see
 * no canvas: documents of docs/, rendered at build into the bundle, so each
 * is written once. Links between them stay on the site; a link to anything
 * else of the repository goes to GitHub.
 *
 * A build told the address it will be served at (`VITE_SITE_URL`) also
 * carries what only the official site should: canonical links, robots.txt,
 * and sitemap.xml. A copy hosted elsewhere has none of them.
 */
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { Marked } from "marked";
import type { HtmlTagDescriptor, Plugin } from "vite";

interface SitePage {
  /** The directory it is served from. */
  slug: string;
  /** Its document, from the repository's root. */
  source: string;
  /** Its name in the pages' navigation. */
  name: string;
  title: string;
  description: string;
}

const PAGES: SitePage[] = [
  {
    slug: "dwg-editor",
    source: "docs/dwg-editor.md",
    name: "DWG and DXF files",
    title: "Free Online DWG and DXF Editor — CadSlate2D",
    description:
      "Open, edit, convert, and plot DWG and DXF drawings in your browser. Free, nothing to install, no account, and the file is never uploaded.",
  },
  {
    slug: "commands",
    source: "docs/commands.md",
    name: "Commands",
    title: "2D CAD Command Reference — CadSlate2D",
    description:
      "Every command of CadSlate2D with its alias, options, and keys: drawing, editing, layers, blocks, dimensions, hatches, constraints, layouts, and plotting.",
  },
  {
    slug: "ai-assistant",
    source: "docs/ai-assistant.md",
    name: "AI assistant",
    title: "AI CAD Assistant: Describe a 2D Drawing — CadSlate2D",
    description:
      "Describe a part, a floor plan, or a whole drawing sheet in plain words, and CadSlate2D's AI drafts it as real 2D CAD geometry you accept or reject.",
  },
];

/** Pages with a tool on them: their own HTML under web/, which Vite builds. */
const TOOLS: Pick<SitePage, "slug" | "name">[] = [
  { slug: "flange-dxf-generator", name: "Flange DXF" },
];
/** Every page beside the app, as the navigation and the sitemap list them. */
const LISTED = [...PAGES, ...TOOLS];
/** Where a tool page's HTML takes the navigation. */
const NAV_PLACE = "<!-- site-nav -->";

const REPOSITORY = "https://github.com/cadslate2d/cadslate2d";
/** The picture a link to the site is shown with. */
const PREVIEW_IMAGE = "docs/images/ai-sheet.png";

const repositoryFile = (path: string) => new URL(`../${path}`, import.meta.url);

const escapeHtml = (text: string) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** Where a link in `source` leads, seen from a page's own directory. */
function siteLink(href: string, source: string): string {
  const root = "https://repository.invalid/";
  const url = new URL(href, root + source);
  if (!url.href.startsWith(root)) return href;
  const path = url.pathname.slice(1);
  const page = PAGES.find((candidate) => candidate.source === path);
  return page ? `../${page.slug}/${url.hash}` : `${REPOSITORY}/blob/main/${path}${url.hash}`;
}

/** A document as HTML, and the pictures it shows. */
function render(source: string): { html: string; images: string[] } {
  const images: string[] = [];
  const marked = new Marked({
    walkTokens(token) {
      if (token.type === "link") token.href = siteLink(token.href, source);
      if (token.type === "image") {
        const path = new URL(token.href, `https://repository.invalid/${source}`).pathname.slice(1);
        images.push(path);
        token.href = `../images/${basename(path)}`;
      }
    },
  });
  const html = marked.parse(readFileSync(repositoryFile(source), "utf8"), { async: false });
  return { html, images };
}

/** The navigation every page has; `home` is how the page reaches the app. */
function navigation(home: string): string {
  const links = LISTED.map((page) => `<a href="${home}${page.slug}/">${page.name}</a>`);
  return `<header>
<nav class="bar" aria-label="Site">
<a class="bar__brand" href="${home}">CadSlate<span>2D</span></a>
${links.join("\n")}
<a href="${REPOSITORY}">GitHub</a>
<a class="bar__open" href="${home}">Open the editor</a>
</nav>
</header>`;
}

/** A whole page; `home` is how it reaches the app. */
function layout(options: { title: string; head: string; body: string; home: string }): string {
  const { title, head, body, home } = options;
  const css =
    readFileSync(new URL("src/ui/theme.css", import.meta.url), "utf8") +
    readFileSync(new URL("site/page.css", import.meta.url), "utf8");
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>${escapeHtml(title)}</title>
${head}
<link rel="icon" href="${home}favicon.ico" sizes="16x16 32x32 48x48">
<link rel="icon" type="image/png" href="${home}favicon-32.png" sizes="32x32">
<style>
${css}</style>
</head>
<body>
${navigation(home)}
<main>
${body}
</main>
</body>
</html>
`;
}

export function sitePages(siteUrl: string | undefined): Plugin {
  // Ending in one slash, however it was given.
  const site = siteUrl && new URL(siteUrl).href.replace(/\/*$/, "/");
  const addressed = (path: string): HtmlTagDescriptor[] =>
    site
      ? [
          { tag: "link", attrs: { rel: "canonical", href: site + path } },
          { tag: "meta", attrs: { property: "og:url", content: site + path } },
          {
            tag: "meta",
            attrs: { property: "og:image", content: `${site}images/${basename(PREVIEW_IMAGE)}` },
          },
          { tag: "meta", attrs: { name: "twitter:card", content: "summary_large_image" } },
        ]
      : [];
  const asText = (tags: HtmlTagDescriptor[]) =>
    tags.map(({ tag, attrs }) => {
      const written = Object.entries(attrs ?? {}).map(
        ([name, value]) => `${name}="${escapeHtml(String(value))}"`,
      );
      return `<${tag} ${written.join(" ")}>`;
    });

  return {
    name: "site-pages",
    apply: "build",
    // The app's page, or a tool's: `/index.html`, `/flange-dxf-generator/index.html`.
    transformIndexHtml: (html, { path }) => ({
      html: html.replace(NAV_PLACE, () => navigation("../")),
      tags: addressed(path.replace(/^\//, "").replace(/index\.html$/, "")),
    }),
    generateBundle() {
      const emit = (fileName: string, source: string | Uint8Array) =>
        this.emitFile({ type: "asset", fileName, source });
      const images = new Set([PREVIEW_IMAGE]);
      for (const page of PAGES) {
        const { html, images: shown } = render(page.source);
        for (const image of shown) images.add(image);
        const head = [
          `<meta name="description" content="${escapeHtml(page.description)}">`,
          `<meta property="og:type" content="article">`,
          `<meta property="og:title" content="${escapeHtml(page.title)}">`,
          `<meta property="og:description" content="${escapeHtml(page.description)}">`,
          ...asText(addressed(`${page.slug}/`)),
        ].join("\n");
        emit(
          `${page.slug}/index.html`,
          layout({ title: page.title, head, body: html, home: "../" }),
        );
      }
      for (const image of images) {
        emit(`images/${basename(image)}`, readFileSync(repositoryFile(image)));
      }
      // Served for any address that is not there, at any depth, so its links
      // start from the root. With it, Cloudflare Pages answers 404 rather
      // than the app for every address.
      emit(
        "404.html",
        layout({
          title: "Page not found — CadSlate2D",
          head: `<meta name="robots" content="noindex">`,
          body: `<h1>Page not found</h1>\n<p>There is nothing at this address. <a href="${site ?? "/"}">Open the editor</a>, or read one of the pages above.</p>`,
          home: site ?? "/",
        }),
      );
      if (site) {
        const addresses = ["", ...LISTED.map((page) => `${page.slug}/`)];
        emit("robots.txt", `User-agent: *\nAllow: /\n\nSitemap: ${site}sitemap.xml\n`);
        emit(
          "sitemap.xml",
          `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${addresses
            .map((path) => `  <url><loc>${escapeHtml(site + path)}</loc></url>`)
            .join("\n")}\n</urlset>\n`,
        );
      }
    },
  };
}
