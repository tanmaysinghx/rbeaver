// Runs before `ng build` and `ng serve`: turns docs/guide/*.md into src/app/generated/, and writes the sitemap.
// Fails on links, anchors and pictures that lead nowhere.
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Marked } from 'marked';

const site = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const guide = resolve(site, '../docs/guide');
const pictures = '../../site/public/';
const out = join(site, 'src/app/generated');
const ORIGIN = 'https://rbeaver.tanmaysinghx.com';

/** The menu, and with it the order of "Next". */
const GROUPS = [
  { title: 'Get started', pages: ['index', 'install', 'first-steps', 'from-dbeaver'] },
  { title: 'Connect', pages: ['connections', 'security', 'databases'] },
  { title: 'Work with data', pages: ['sql-editor', 'results', 'tables', 'compare', 'files-and-joins'] },
  { title: 'More tools', pages: ['safety', 'ai', 'scripts', 'cli'] },
  { title: 'Reference', pages: ['shortcuts', 'files', 'troubleshooting', 'build'] },
];

const url = (page) => (page === 'index' ? '/docs' : `/docs/${page}`);
const escape = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const unescape = (s) => s.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&');
const plain = (html) => unescape(html.replace(/<[^>]+>/g, ' ')).replace(/\s+/g, ' ').trim();
// the same anchors as GitHub makes, so that links work there too
const anchor = (html) => plain(html).toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').replace(/\s/g, '-');

/** Width and height of a .webp file, so that the page doesn't jump while pictures load. */
function size(file) {
  const b = readFileSync(file);
  switch (b.toString('latin1', 12, 16)) {
    case 'VP8 ':
      return [b.readUInt16LE(26) & 0x3fff, b.readUInt16LE(28) & 0x3fff];
    case 'VP8L': {
      const n = b.readUInt32LE(21);
      return [(n & 0x3fff) + 1, ((n >> 14) & 0x3fff) + 1];
    }
    case 'VP8X':
      return [b.readUIntLE(24, 3) + 1, b.readUIntLE(27, 3) + 1];
  }
  throw new Error(`${file} is not a .webp file`);
}

const problems = [];
const links = [];

function render(name) {
  const source = readFileSync(join(guide, `${name}.md`), 'utf8').replace(/\r/g, '');
  const [, head, body] = source.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/) ?? [];
  if (!head) throw new Error(`${name}.md has no title and description`);
  const field = (key) => head.match(new RegExp(`^${key}: (.+)$`, 'm'))?.[1] ?? problems.push(`${name}.md: no ${key}`);

  const toc = [];
  const sections = [{ id: '', title: '', html: '' }];
  const marked = new Marked({
    renderer: {
      heading({ tokens, depth }) {
        const html = this.parser.parseInline(tokens);
        const id = anchor(html);
        if (toc.some((h) => h.id === id)) problems.push(`${name}.md: two headings called “${plain(html)}”`);
        toc.push({ id, title: plain(html), depth });
        return `<h${depth} id="${id}">${html}<a class="anchor" href="${url(name)}#${id}" aria-label="Link to this section">#</a></h${depth}>`;
      },
      link({ href, tokens }) {
        const html = this.parser.parseInline(tokens);
        const [, page, hash] = href.match(/^(?:([\w-]+)\.md)?(?:#([\w-]+))?$/) ?? [];
        if (page || hash) {
          links.push({ from: name, page: page ?? name, hash });
          return `<a href="${url(page ?? name)}${hash ? `#${hash}` : ''}">${html}</a>`;
        }
        if (!/^(https:\/\/|\/#)/.test(href)) problems.push(`${name}.md: strange link ${href}`);
        return `<a href="${escape(href)}">${html}</a>`;
      },
      image({ href, text }) {
        const file = join(guide, href);
        if (!href.startsWith(pictures) || !existsSync(file)) {
          problems.push(`${name}.md: no picture ${href}`);
          return '';
        }
        const [w, h] = size(file);
        return `<img src="/${href.slice(pictures.length)}" width="${w}" height="${h}" loading="lazy" alt="${escape(text)}">`;
      },
      code({ text, lang }) {
        return `<div class="code"><pre tabindex="0"><code class="${escape(lang ?? '')}">${escape(text)}</code></pre><button type="button" data-copy>Copy</button></div>`;
      },
      codespan({ text }) {
        // `Ctrl+Enter` → keys
        if (/^((Ctrl|Alt|Shift|Cmd|Option)(\+\S+)*|F\d+|Enter)$/.test(text)) {
          return text.split(/\+(?=.)/).map((k) => `<kbd>${escape(k)}</kbd>`).join('+');
        }
        return `<code>${escape(text)}</code>`;
      },
      table(token) {
        const cells = (row, tag) => row.map((c) => `<${tag}>${this.parser.parseInline(c.tokens)}</${tag}>`).join('');
        const rows = token.rows.map((r) => `<tr>${cells(r, 'td')}</tr>`).join('');
        return `<div class="table" tabindex="0"><table><thead><tr>${cells(token.header, 'th')}</tr></thead><tbody>${rows}</tbody></table></div>`;
      },
    },
  });
  const html = marked.parse(body);

  // what the search looks through: one entry per section
  for (const part of html.split(/(?=<h[23] id=)/)) {
    const heading = part.match(/^<h[23] id="([^"]*)">([\s\S]*?)<a class="anchor"/);
    if (heading) sections.push({ id: heading[1], title: plain(heading[2]), html: part.replace(/^<h[23][\s\S]*?<\/h[23]>/, '') });
    else sections[0].html += part;
  }
  const text = (s) => plain(s.replace(/<button[\s\S]*?<\/button>/g, ''));
  return {
    slug: name === 'index' ? '' : name,
    title: field('title'),
    description: field('description'),
    toc,
    html,
    search: sections.map((s) => ({ id: s.id, title: s.title, text: text(s.html) })),
  };
}

const order = GROUPS.flatMap((g) => g.pages);
for (const f of readdirSync(guide)) {
  if (f.endsWith('.md') && !order.includes(f.slice(0, -3))) problems.push(`${f} isn't in GROUPS of site/tools/prepare.mjs`);
}
const pages = new Map(order.map((name) => [name, render(name)]));
for (const { from, page, hash } of links) {
  const target = pages.get(page);
  if (!target) problems.push(`${from}.md: no page ${page}.md`);
  else if (hash && !target.toc.some((h) => h.id === hash)) problems.push(`${from}.md: no section #${hash} in ${page}.md`);
}
if (problems.length) {
  console.error(`The guide has problems:\n  ${problems.join('\n  ')}`);
  process.exit(1);
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const write = (file, text) => writeFileSync(join(out, file), `// Generated by tools/prepare.mjs. Don't edit.\n${text}`);
const json = (v) => JSON.stringify(v, null, 1);
for (const [name, { html, toc }] of pages) {
  write(`page-${name}.ts`, `export default ${json({ html, toc: toc.filter((h) => h.depth === 2) })};\n`);
}
const entry = (name) => {
  const { slug, title, description } = pages.get(name);
  return { slug, title, description };
};
write('guide.ts', [
  `export const GROUPS = ${json(GROUPS.map((g) => ({ title: g.title, pages: g.pages.map(entry) })))};`,
  `export const LOAD: Record<string, () => Promise<{ default: { html: string; toc: { id: string; title: string }[] } }>> = {`,
  ...order.map((name) => `  ${JSON.stringify(pages.get(name).slug)}: () => import('./page-${name}'),`),
  `};\n`,
].join('\n'));
write('search.ts', `export default ${json([...pages.values()].flatMap((p) => p.search.map((s) => ({ slug: p.slug, page: p.title, ...s }))))};\n`);

// The pipeline names the newest release; without one the download buttons would lead nowhere.
const release = (process.env.RELEASE ?? '').trim();
if (release && !/^v\d+\.\d+\.\d+$/.test(release)) throw new Error(`RELEASE is "${release}", expected something like v1.2.3`);
// The macOS download is built apart from the others and may come later, or not at all.
const macos = !!release && process.env.RELEASE_MACOS === 'true';
write('release.ts', [
  `/** The newest published version, empty while there is none. */`,
  `export const RELEASE: string = ${JSON.stringify(release)};`,
  `/** Whether that release has a macOS download. */`,
  `export const RELEASE_MACOS: boolean = ${macos};\n`,
].join('\n'));

const addresses = ['/', ...order.map((name) => `${url(name)}/`)];
writeFileSync(
  join(site, 'public/sitemap.xml'),
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${addresses.map((a) => `  <url><loc>${ORIGIN}${a}</loc></url>\n`).join('')}</urlset>\n`,
);
console.log(`${pages.size} pages of the guide, release: ${release || 'none yet'}${release && !macos ? ', without macOS' : ''}`);
