import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

function countDeclarations(module, pattern) {
  const dir = join(here, '../datamodel', module);
  let count = 0;
  for (const file of readdirSync(dir)) {
    if (!file.endsWith('.dm')) continue;
    const declarations = readFileSync(join(dir, file), 'utf8');
    count += [...declarations.matchAll(pattern)].length;
  }
  return count;
}

function operationCount() {
  const operation = /^\s*operation\s+\w+@\d+\b/gm;
  const registry = readFileSync(join(here, '../datamodel/wire/operation_ids.dm'), 'utf8');
  const system = registry.match(/enum SystemOperation \{([^}]+)\}/)[1];
  return countDeclarations('protocols/client', operation)
    + countDeclarations('protocols/cluster', operation)
    + [...system.matchAll(/^\s*\w+@\d+\b/gm)].length;
}

const figures = new Map();
for (const file of ['block-examples.html', 'authority-example.html']) {
  const examples = readFileSync(join(here, file), 'utf8');
  for (const [html, id] of examples.matchAll(/<figure id="([^"]+)">[\s\S]*?<\/figure>/g)) {
    figures.set(id, html);
  }
}

const escapeHtml = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const slugify = (s) => s.toLowerCase().replace(/`/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

function splitFrontMatter(text) {
  const match = text.match(/^---\n([\s\S]*?)\n---\n/);
  if (!match) throw new Error('spec.md must start with front matter');
  const meta = {};
  for (const line of match[1].split('\n')) {
    const colon = line.indexOf(':');
    meta[line.slice(0, colon).trim()] = line.slice(colon + 1).trim();
  }
  return { meta, body: text.slice(match[0].length) };
}

const blockStart = /^(```|#{2,4} |\||- |\d+\. )/;

function parseBlocks(lines) {
  const blocks = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.trim() === '') {
      i++;
    } else if (line.startsWith('```')) {
      const body = [];
      for (i++; !lines[i].startsWith('```'); i++) body.push(lines[i]);
      i++;
      blocks.push({ type: 'code', text: body.join('\n') });
    } else if (/^#{2,4} /.test(line)) {
      const [, hashes, text] = line.match(/^(#+) (.*)$/);
      blocks.push({ type: 'heading', level: hashes.length, text });
      i++;
    } else if (line.startsWith('|')) {
      const rows = [];
      while (i < lines.length && lines[i].startsWith('|')) rows.push(lines[i++]);
      blocks.push({ type: 'table', rows });
    } else if (/^(-|\d+\.) /.test(line)) {
      const ordered = !line.startsWith('-');
      const items = [];
      while (i < lines.length) {
        const item = lines[i].match(/^(-|\d+\.) (.*)$/);
        if (item) items.push(item[2]);
        else if (lines[i].startsWith('  ') && lines[i].trim() !== '') items[items.length - 1] += ' ' + lines[i].trim();
        else break;
        i++;
      }
      blocks.push({ type: ordered ? 'ol' : 'ul', items });
    } else {
      const text = [];
      while (i < lines.length && lines[i].trim() !== '' && !blockStart.test(lines[i])) text.push(lines[i++].trim());
      blocks.push({ type: 'p', text: text.join(' ') });
    }
  }
  return blocks;
}

function assignHeadings(blocks) {
  const ids = new Map();
  let chapter = null;
  for (const block of blocks.filter((b) => b.type === 'heading')) {
    const numbered = block.text.match(/^(\d+(?:\.\d+)*)\.? (.*)$/);
    block.number = numbered ? numbered[1] : '';
    block.title = numbered ? numbered[2] : block.text;
    let id = slugify(block.title);
    if (ids.has(id)) id = `${chapter.id}-${id}`;
    if (ids.has(id)) throw new Error(`duplicate heading id ${id}`);
    block.id = id;
    ids.set(id, block);
    if (block.level === 2) chapter = block;
  }
  return ids;
}

function inline(text, ids) {
  const codes = [];
  let html = text.replace(/`([^`]+)`/g, (_, code) => `\u0000${codes.push(code) - 1}\u0000`);
  html = escapeHtml(html);
  html = html.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, label, href) => {
    if (label === '§') {
      const target = ids.get(href.slice(1));
      if (!target) throw new Error(`unknown section reference ${href}`);
      return `<a class="ref" href="${href}">§${target.number} ${escapeHtml(target.title)}</a>`;
    }
    const external = /^https?:/.test(href) ? ' rel="noopener"' : '';
    return `<a href="${href}"${external}>${label}</a>`;
  });
  html = html.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  html = html.replace(/\*([^*]+)\*/g, '<em>$1</em>');
  return html.replace(/\u0000(\d+)\u0000/g, (_, n) => `<code>${escapeHtml(codes[n])}</code>`);
}

function cells(row) {
  return row.split('|').slice(1, -1).map((cell) => cell.trim());
}

function renderBlock(block, ids) {
  switch (block.type) {
    case 'heading': {
      const number = block.number ? `<span class="secno">${block.number}</span>` : '';
      return `<h${block.level} id="${block.id}">${number}<span class="title">${inline(block.title, ids)}</span><a class="self" href="#${block.id}" aria-label="Link to this section">§</a></h${block.level}>`;
    }
    case 'code':
      return `<pre><code>${escapeHtml(block.text)}</code></pre>`;
    case 'table': {
      const [head, , ...rows] = block.rows;
      const th = cells(head).map((c) => `<th>${inline(c, ids)}</th>`).join('');
      const tr = rows.map((r) => `<tr>${cells(r).map((c) => `<td>${inline(c, ids)}</td>`).join('')}</tr>`).join('\n');
      return `<div class="table"><table><thead><tr>${th}</tr></thead><tbody>\n${tr}\n</tbody></table></div>`;
    }
    case 'ul':
    case 'ol':
      return `<${block.type}>${block.items.map((item) => `<li>${inline(item, ids)}</li>`).join('\n')}</${block.type}>`;
    case 'p': {
      const figure = block.text.match(/^\{\{figure ([\w-]+)\}\}$/);
      if (figure) {
        if (!figures.has(figure[1])) throw new Error(`Unknown figure ${figure[1]}`);
        return figures.get(figure[1]);
      }
      const todo = block.text.match(/^\*To be written[.:]\*\s*(.*)$/);
      if (todo) {
        const rest = todo[1] ? inline(todo[1].charAt(0).toUpperCase() + todo[1].slice(1), ids) : '';
        return `<p class="todo"><span class="todo-label">To be written</span>${rest}</p>`;
      }
      return `<p>${inline(block.text, ids)}</p>`;
    }
  }
}

function renderBody(blocks, ids) {
  const out = [];
  let open = false;
  for (const block of blocks) {
    if (block.type === 'heading' && block.level === 2) {
      if (open) out.push('</section>');
      out.push(`<section class="${block.number ? 'chapter' : 'front'}">`);
      open = true;
    }
    out.push(renderBlock(block, ids));
  }
  if (open) out.push('</section>');
  return out.join('\n');
}

function renderToc(blocks, ids) {
  const items = [];
  for (const block of blocks.filter((b) => b.type === 'heading' && b.level <= 3)) {
    const link = `<a href="#${block.id}"><span class="n">${block.number}</span><span class="t">${inline(block.title, ids)}</span></a>`;
    if (block.level === 2) items.push({ link, children: [] });
    else items[items.length - 1].children.push(`<li>${link}</li>`);
  }
  return items
    .map(({ link, children }) => `<li>${link}${children.length ? `<ol>${children.join('')}</ol>` : ''}</li>`)
    .join('\n');
}

const { meta, body } = splitFrontMatter(readFileSync(join(here, 'spec.md'), 'utf8'));
const entity = /^type\s+\w+@R\d+\b/gm;
const coreTypes = countDeclarations('entities/core', entity);
const reportedTypes = countDeclarations('entities/reported', entity);
const blocks = parseBlocks(body
  .replaceAll('{{operationCount}}', String(operationCount()))
  .replaceAll('{{entityTypes}}', String(coreTypes + reportedTypes))
  .replaceAll('{{coreTypes}}', String(coreTypes))
  .replaceAll('{{reportedTypes}}', String(reportedTypes))
  .split('\n'));
const ids = assignHeadings(blocks);
const template = readFileSync(join(here, 'template.html'), 'utf8');
const fill = {
  title: escapeHtml(meta.title),
  version: escapeHtml(meta.version),
  status: escapeHtml(meta.status),
  date: escapeHtml(meta.date),
  toc: renderToc(blocks, ids),
  body: renderBody(blocks, ids),
};
const html = template.replace(/\{\{(\w+)\}\}/g, (_, key) => {
  if (!(key in fill)) throw new Error(`template names unknown field ${key}`);
  return fill[key];
});
writeFileSync(join(here, 'index.html'), html);
