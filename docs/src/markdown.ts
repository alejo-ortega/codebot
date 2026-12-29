import { readFile, writeFile } from 'node:fs/promises';
import type { AstroIntegration } from 'astro';
import { select, selectAll } from 'hast-util-select';
import rehypeParse from 'rehype-parse';
import rehypeRemark from 'rehype-remark';
import remarkGfm from 'remark-gfm';
import remarkStringify from 'remark-stringify';
import { unified } from 'unified';

const processor = unified()
  .use(rehypeParse)
  .use(rehypeRemark)
  .use(remarkGfm)
  .use(remarkStringify, { bullet: '-' });

/** Lets an agent that reads only llms.txt decide what to run. */
const guidance = `Use codebot from inside a Git checkout:

- \`codebot ask "QUESTION" --json\` when you know what the code does but not its name.
- \`codebot search NAME --format locations --json\` when you know the name.
- Queries refresh automatically. Use \`codebot index --verify --json\` if file sizes and timestamps were preserved.

Results are paths and line ranges, not answers. Read the source before relying on them. Matching is lexical, so use words likely to appear in the code. Use text search for strings, callers and references. If a command fails, \`error.code\` says what to fix.`;

type Element = NonNullable<ReturnType<typeof select>>;

const text = (value: string) => ({ type: 'text' as const, value });
const element = (tagName: string, children: Element['children'], properties = {}): Element =>
  ({ type: 'element', tagName, properties, children });
const textContent = (node: any): string =>
  node.type === 'text' ? node.value : (node.children ?? []).map(textContent).join('');

/** Turns Starlight's interactive HTML into plain elements that survive Markdown conversion. */
function simplify(content: Element, url: URL) {
  // Icons, filter controls, chart axes and labels that only repeat a column heading.
  const noise = '.sl-anchor-link, svg, script, style, [aria-hidden="true"], .sr-only, .controls, .mobile-label, tfoot';
  for (const node of selectAll(noise, content)) {
    Object.assign(node, element('span', []));
  }

  // Items laid out with CSS gaps have no spaces between them in the HTML.
  for (const node of selectAll('.overview .meta, .comparison figcaption', content)) {
    const parts = node.children.map((child) => textContent(child).trim()).filter(Boolean);
    Object.assign(node, element('p', [text(parts.join(' · ').replaceAll('· ·', '·'))]));
  }

  // The comparison sits on its own line on screen; in text it needs a separator.
  for (const note of selectAll('.proof small', content)) {
    Object.assign(note, element('span', [text(`(${textContent(note).trim()})`)]));
  }

  // Code lines are separate divs; the copy button holds the original source.
  for (const block of selectAll('.expressive-code', content)) {
    const code = select('[data-code]', block)?.properties.dataCode;
    if (typeof code !== 'string') continue;
    const language = select('pre', block)?.properties.dataLanguage;
    Object.assign(block, element('pre', [
      element('code', [text(code.replaceAll('\x7f', '\n'))], { className: [`language-${language}`] }),
    ]));
  }

  // Keep every tab panel, labelled with its tab.
  for (const tabs of selectAll('starlight-tabs', content).reverse()) {
    const labels = new Map(selectAll('[role="tab"]', tabs).map((tab) => [tab.properties.id, textContent(tab).trim()]));
    const panels = tabs.children.filter((child) => child.type === 'element' && child.properties.role === 'tabpanel');
    Object.assign(tabs, element('div', (panels as Element[]).flatMap((panel) => {
      const label = labels.get(String(panel.properties.ariaLabelledBy)) ?? '';
      return [element('p', [element('strong', [text(label)])]), element('div', panel.children)];
    })));
  }

  for (const link of selectAll('a[href]', content)) {
    link.properties.href = new URL(String(link.properties.href), url).href;
  }
  for (const image of selectAll('img[src]', content)) {
    image.properties.src = new URL(String(image.properties.src), url).href;
  }
}

/** Writes a Markdown copy of every built page, plus llms.txt and llms-full.txt. */
export default function markdown(): AstroIntegration {
  let root: URL;
  return {
    name: 'codebot-markdown',
    hooks: {
      'astro:config:done': ({ config }) => {
        root = new URL(config.base.replace(/\/?$/, '/'), config.site);
      },
      'astro:build:done': async ({ dir, pages }) => {
        const english: { title: string; description: string; url: string; body: string }[] = [];

        for (const { pathname } of [...pages].sort((a, b) => a.pathname.localeCompare(b.pathname))) {
          const path = pathname.replace(/\/$/, '');
          if (path.endsWith('404')) continue;

          const tree = processor.parse(await readFile(new URL(`${pathname}index.html`, dir), 'utf8'));
          const content = select('.sl-markdown-content', tree);
          if (!content) continue;
          simplify(content, new URL(pathname, root));

          const title = textContent(select('h1', tree)).trim();
          const description = String(select('meta[name="description"]', tree)?.properties.content ?? '');
          const page = element('div', [
            element('h1', [text(title)]),
            ...(description ? [element('blockquote', [element('p', [text(description)])])] : []),
            content,
          ]);
          const body = processor.stringify(await processor.run({ type: 'root', children: [page] }));
          const file = `${path || 'index'}.md`;
          await writeFile(new URL(file, dir), body);

          if (select('html', tree)?.properties.lang === 'en') {
            english.push({ title: path ? title : 'Overview', description, url: new URL(file, root).href, body });
          }
        }

        const summary = english.find((page) => page.url === new URL('index.md', root).href)?.description;
        const list = english
          .map(({ title, url, description }) => `- [${title}](${url})${description ? `: ${description}` : ''}`)
          .join('\n');
        await writeFile(new URL('llms.txt', dir),
          `# codebot\n\n> ${summary}\n\n${guidance}\n\n## Docs\n\n${list}\n\n## Optional\n\n- [All pages in one file](${new URL('llms-full.txt', root).href})\n`);
        await writeFile(new URL('llms-full.txt', dir), english.map((page) => page.body).join('\n'));
      },
    },
  };
}
