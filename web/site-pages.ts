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
import { basename, dirname } from "node:path";
import { Marked, type Token, type Tokens } from "marked";
import type { HtmlTagDescriptor, Plugin } from "vite";
import { requestsOf, stepsOf } from "./site/lesson.ts";
import { askHash } from "./src/app/ask-link.ts";

interface SitePage {
  /** The directory it is served from. */
  slug: string;
  /** Its document, from the repository's root. */
  source: string;
  /** Its name in the pages' navigation. */
  name: string;
  title: string;
  description: string;
  /** The page it is a chapter of, by its slug: its own is beneath that one's. */
  parent?: string;
  /** Beneath its parent but none of its chapters: read on its own, in no order. */
  aside?: true;
  /** Whether a command it names leads to that command in the reference. */
  linksCommands?: true;
}

/** In the order the navigation has them, and a tutorial's chapters are read. */
export const PAGES: SitePage[] = [
  {
    slug: "tutorial",
    source: "docs/tutorial/index.md",
    name: "Tutorial",
    title: "Learn 2D CAD Online, Free: A Tutorial for Beginners — CadSlate2D",
    description:
      "Learn 2D CAD from nothing in your browser: draw a mounting plate step by step, with every line to type. Free, with nothing to install and no account.",
  },
  {
    slug: "tutorial/first-drawing",
    parent: "tutorial",
    source: "docs/tutorial/first-drawing.md",
    name: "Your first drawing",
    title: "Your First CAD Drawing: Lines, Rectangles, and Undo — CadSlate2D",
    description:
      "A first CAD lesson for complete beginners: what is on the screen, how to give a command and read its prompt, and how to draw, undo, and move around.",
  },
  {
    slug: "tutorial/precision",
    parent: "tutorial",
    source: "docs/tutorial/precision.md",
    name: "Exact sizes and positions",
    title: "CAD Coordinates and Object Snaps Explained — CadSlate2D",
    description:
      "How to draw to exact size in CAD: absolute, relative, and polar coordinates, typing a distance, object snaps, ORTHO and POLAR, on a plate with five holes.",
  },
  {
    slug: "tutorial/editing",
    parent: "tutorial",
    source: "docs/tutorial/editing.md",
    name: "Changing what you drew",
    title: "Edit a CAD Drawing: Select, Move, Trim, Fillet, Array — CadSlate2D",
    description:
      "How to change a CAD drawing: select objects and use grips, then erase, move, copy, mirror, trim, offset, round corners with FILLET, and repeat with ARRAY.",
  },
  {
    slug: "tutorial/layers",
    parent: "tutorial",
    source: "docs/tutorial/layers.md",
    name: "Layers",
    title: "CAD Layers Explained: Colours, Linetypes, Lineweights — CadSlate2D",
    description:
      "How CAD layers work, on a real part: make layers, give them a colour, a linetype, and a lineweight, move objects to them, and hide or lock them.",
  },
  {
    slug: "tutorial/annotation",
    parent: "tutorial",
    source: "docs/tutorial/annotation.md",
    name: "Dimensions, notes, and hatching",
    title: "How to Dimension a CAD Drawing, with Notes and Hatching — CadSlate2D",
    description:
      "How to dimension a CAD drawing: widths, heights, hole positions, and diameters, then leaders, text, and a hatched section, on a mounting plate.",
  },
  {
    slug: "tutorial/plotting",
    parent: "tutorial",
    source: "docs/tutorial/plotting.md",
    name: "Printing to PDF",
    title: "Print a CAD Drawing to PDF at Scale, with a Title Block — CadSlate2D",
    description:
      "How to print a CAD drawing to PDF at an exact scale: a border and title block, a layout with a viewport, and a sheet you can check with a ruler.",
  },
  {
    slug: "tutorial/files",
    parent: "tutorial",
    source: "docs/tutorial/files.md",
    name: "Saving and sharing files",
    title: "Save and Convert DXF and DWG Files in the Browser — CadSlate2D",
    description:
      "How to save a CAD drawing as DXF or DWG, which to send to a laser cutter, how to open files from others, and how a closed tab gives its drawing back.",
  },
  {
    slug: "tutorial/blocks",
    parent: "tutorial",
    source: "docs/tutorial/blocks.md",
    name: "Blocks",
    title: "CAD Blocks and Attributes: Draw Once, Use Everywhere — CadSlate2D",
    description:
      "How to use CAD blocks: make one, place it many times, change every copy at once, and add attributes that ask for the words of a label.",
  },
  {
    slug: "tutorial/constraints",
    parent: "tutorial",
    source: "docs/tutorial/constraints.md",
    name: "Constraints and parts",
    title: "Parametric 2D CAD: Constraints and Parts by Numbers — CadSlate2D",
    description:
      "How parametric 2D drawing works: a plate that changes size by one number, geometric and dimensional constraints, and ready-made slots and flanges.",
  },
  {
    slug: "tutorial/ai",
    parent: "tutorial",
    source: "docs/tutorial/ai.md",
    name: "Drawing with the AI",
    title: "Draw with AI: How to Ask for a CAD Drawing — CadSlate2D",
    description:
      "How to describe a drawing so that the AI gets it right: sizes and positions, parts that stay consistent, floor plans, and whole sheets, with requests to try.",
  },
  {
    slug: "tutorial/autocad-users",
    parent: "tutorial",
    aside: true,
    linksCommands: true,
    source: "docs/tutorial/autocad-users.md",
    name: "For AutoCAD users",
    title: "Free Online CAD for AutoCAD Users: What Is the Same — CadSlate2D",
    description:
      "Coming from AutoCAD to CadSlate2D: the commands, aliases, and keys that are the same, the habits to change, what is missing with what to use, and what is new.",
  },
  {
    slug: "features",
    linksCommands: true,
    source: "docs/features.md",
    name: "Features",
    title: "Free 2D CAD Features: Everything CadSlate2D Does",
    description:
      "Everything CadSlate2D does, free in your browser: drawing, editing, layers, dimensions, blocks, constraints, floor plans, sheets, PDF, DWG and DXF, and AI.",
  },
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
/** Every page beside the app, as the sitemap lists them. */
const LISTED = [...PAGES, ...TOOLS];
/** Those the navigation has: a chapter is reached from its tutorial. */
const TOP = [...PAGES.filter((page) => page.parent === undefined), ...TOOLS];
/** Where a tool page's HTML takes the navigation. */
const NAV_PLACE = "<!-- site-nav -->";

const REPOSITORY = "https://github.com/cadslate2d/cadslate2d";
/** The app as a document links to it, so that the link works on GitHub too. */
const OFFICIAL = "https://cadslate2d.com/";
/** The picture a link to the site is shown with. */
const PREVIEW_IMAGE = "docs/images/ai-sheet.png";

const repositoryFile = (path: string) => new URL(`../${path}`, import.meta.url);

const escapeHtml = (text: string) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** From a page to the app: `../` for each directory of its address. */
const homeOf = (slug: string) => "../".repeat(slug.split("/").length);

/** The name a heading is linked to by, as GitHub makes it. */
const headingId = (text: string) =>
  text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .trim()
    .replace(/\s/g, "-");

/** Where the site has a drawing of docs/ that a page gives its reader to open. */
const drawingAddress = (path: string) => path.replace(/^docs\//, "");

/** The reference's document, a row of its tables to a command. */
const REFERENCE = "docs/commands.md";
const codes = (markdown: string) =>
  [...markdown.matchAll(/`([^`]+)`/g)].map(([, code]) => code ?? "");

/**
 * What each command and alias is linked to by in the reference: the first
 * command of its row, in small letters.
 */
export function commandAnchors(reference: string): Map<string, string> {
  const anchors = new Map<string, string>();
  // The commands' table is before the first page of prose about them.
  const [table = ""] = reference.split("\n## Object snaps");
  for (const [, named = "", aliases = ""] of table.matchAll(/^\| (`[^|]*) \| ([^|]*?) ?\| /gm)) {
    const [first] = codes(named);
    if (first === undefined || !/^-?[A-Z]+$/.test(first)) continue;
    for (const name of [...codes(named), ...codes(aliases)])
      if (!anchors.has(name)) anchors.set(name, first.toLowerCase());
  }
  return anchors;
}

/** Where a link in `source` leads, seen from a page `home` leads from. */
function siteLink(href: string, source: string, home: string): string {
  if (href.startsWith(OFFICIAL)) return home + href.slice(OFFICIAL.length);
  if (href.startsWith("#")) return href;
  const root = "https://repository.invalid/";
  const url = new URL(href, root + source);
  if (!url.href.startsWith(root)) return href;
  const path = url.pathname.slice(1);
  if (path.endsWith(".dxf")) return home + drawingAddress(path);
  const page = PAGES.find((candidate) => candidate.source === path);
  return page ? `${home}${page.slug}/${url.hash}` : `${REPOSITORY}/blob/main/${path}${url.hash}`;
}

/** A `cad` block: what to type or point at, beside what the command line says to it. */
function typedBlock(block: string): string {
  const steps = stepsOf(block);
  const answered = steps.some((step) => step.says !== undefined);
  const rows = steps.map(({ shown, typed, says = "" }) => {
    const does = typed ? `<code>${escapeHtml(shown)}</code>` : escapeHtml(shown);
    const step = typed === "" ? "<kbd>Enter</kbd>" : does;
    return `<tr><th scope="row">${step}</th>${answered ? `<td>${escapeHtml(says)}</td>` : ""}</tr>`;
  });
  return `<table class="typed">
<thead><tr><th scope="col">You type or click</th>${answered ? `<th scope="col">The command line says</th>` : ""}</tr></thead>
<tbody>
${rows.join("\n")}
</tbody>
</table>
`;
}

/** An `ask` block: each request with a link that puts it in the assistant's prompt. */
function askBlock(block: string, home: string): string {
  const items = requestsOf(block).map((request) => {
    const link = `<a href="${home}${escapeHtml(askHash(request))}" target="_blank" rel="noopener" aria-label="Try it: ${escapeHtml(request)}">Try it</a>`;
    return `<li><span>${escapeHtml(request)}</span> ${link}</li>`;
  });
  return `<ul class="ask">\n${items.join("\n")}\n</ul>\n`;
}

/** A page's document as HTML, the pictures it shows, and the drawings it gives. */
function render({ source, slug, linksCommands }: SitePage) {
  const home = homeOf(slug);
  const anchors = commandAnchors(readFileSync(repositoryFile(REFERENCE), "utf8"));
  /** The reference's own names for its commands, which links lead to. */
  const places = new Map<Token, string>();
  const images: string[] = [];
  const drawings: string[] = [];
  const marked = new Marked({
    walkTokens(token) {
      if (token.type === "table" && source === REFERENCE)
        for (const [cell] of (token as Tokens.Table).rows) {
          const name = cell?.tokens.find((each) => each.type === "codespan") as
            Tokens.Codespan | undefined;
          if (name && anchors.get(name.text) === name.text.toLowerCase())
            places.set(name, name.text.toLowerCase());
        }
      if (token.type === "link") {
        if (/^[\w-]+\.dxf$/.test(token.href)) drawings.push(`${dirname(source)}/${token.href}`);
        token.href = siteLink(token.href, source, home);
      }
      if (token.type === "image") {
        const path = new URL(token.href, `https://repository.invalid/${source}`).pathname.slice(1);
        images.push(path);
        token.href = `${home}images/${basename(path)}`;
      }
    },
    renderer: {
      heading({ tokens, depth, text }) {
        return `<h${depth} id="${headingId(text)}">${this.parser.parseInline(tokens)}</h${depth}>\n`;
      },
      // Into the editor, a link opens beside the page: the reader needs both.
      link({ href, tokens }) {
        const editor = href === home || href.startsWith(`${home}#`);
        const beside = editor ? ` target="_blank" rel="noopener"` : "";
        const saved = href.endsWith(".dxf") ? " download" : "";
        return `<a href="${escapeHtml(href)}"${beside}${saved}>${this.parser.parseInline(tokens)}</a>`;
      },
      codespan(token) {
        const { text } = token;
        const place = places.get(token);
        const code = `<code${place === undefined ? "" : ` id="${place}"`}>${escapeHtml(text)}</code>`;
        const anchor = linksCommands && anchors.get(text);
        return anchor ? `<a href="${home}commands/#${anchor}">${code}</a>` : code;
      },
      code({ text, lang }) {
        if (lang === "cad") return typedBlock(text);
        if (lang === "ask") return askBlock(text, home);
        return false;
      },
    },
  });
  const html = marked.parse(readFileSync(repositoryFile(source), "utf8"), { async: false });
  return { html, images, drawings };
}

/** The navigation every page has; `home` is how the page reaches the app. */
function navigation(home: string): string {
  const links = TOP.map((page) => `<a href="${home}${page.slug}/">${page.name}</a>`);
  return `<header>
<nav class="bar" aria-label="Site">
<a class="bar__brand" href="${home}">CadSlate<span>2D</span></a>
${links.join("\n")}
<a href="${REPOSITORY}">GitHub</a>
<a class="bar__open" href="${home}">Open the editor</a>
</nav>
</header>`;
}

/** The chapters of `book`, in the order they are read. */
const chaptersOf = (book: Pick<SitePage, "slug">) =>
  PAGES.filter((page) => page.parent === book.slug && !page.aside);

/** Round a chapter: where it is above it; below, the ones either side, and all of them. */
function chapter(page: SitePage, html: string, home: string): string {
  const book = PAGES.find((candidate) => candidate.slug === page.parent);
  if (!book) return html;
  const chapters = chaptersOf(book);
  const at = chapters.indexOf(page);
  const link = (to: SitePage, text = to.name, rel = "") =>
    `<a href="${home}${to.slug}/"${rel && ` rel="${rel}"`}>${text}</a>`;
  const before = chapters[at - 1];
  const after = chapters[at + 1];
  const list = chapters.map((each) =>
    each === page ? `<li aria-current="page">${each.name}</li>` : `<li>${link(each)}</li>`,
  );
  const place = page.aside ? page.name : `Chapter ${at + 1} of ${chapters.length}`;
  const turn = `<nav class="turn" aria-label="Previous and next">
${before ? link(before, `← ${before.name}`, "prev") : link(book, `← ${book.name}`)}
${after ? link(after, `${after.name} →`, "next") : ""}
</nav>
`;
  return `<nav class="crumbs" aria-label="Breadcrumb">${link(book)} › ${place}</nav>
${html}
${page.aside ? "" : turn}<nav class="chapters" aria-label="Chapters">
<h2>All the chapters</h2>
<ol>
${list.join("\n")}
</ol>
</nav>`;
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
      const drawings = new Set<string>();
      for (const page of PAGES) {
        const home = homeOf(page.slug);
        const { html, ...shown } = render(page);
        for (const image of shown.images) images.add(image);
        for (const drawing of shown.drawings) drawings.add(drawing);
        const head = [
          `<meta name="description" content="${escapeHtml(page.description)}">`,
          `<meta property="og:type" content="article">`,
          `<meta property="og:title" content="${escapeHtml(page.title)}">`,
          `<meta property="og:description" content="${escapeHtml(page.description)}">`,
          ...asText(addressed(`${page.slug}/`)),
        ].join("\n");
        emit(
          `${page.slug}/index.html`,
          layout({ title: page.title, head, body: chapter(page, html, home), home }),
        );
      }
      for (const image of images) {
        emit(`images/${basename(image)}`, readFileSync(repositoryFile(image)));
      }
      for (const drawing of drawings) {
        emit(drawingAddress(drawing), readFileSync(repositoryFile(drawing)));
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
