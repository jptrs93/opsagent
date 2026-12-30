import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { declarations } from './vendor/bunait-view.js';
import { operationRegistry, changeRules } from './operations.mjs';
import { lawIndex, permissions } from './laws.mjs';

const here = dirname(fileURLToPath(import.meta.url));

const operations = operationRegistry(join(here, '../datamodel'));

const operationIds = new Set(operations.map(op => `operation-${op.group}.${op.name}`));
const previousAnchors = new Map([
  ['signing-context', 'operation-specific-signing-context'],
  ['data-model-reference', 'a-data-model-reference'],
  ['entity-catalogue', 'a-1-entity-catalogue'],
  ['event-log-types', 'a-2-event-log-types'],
  ['control-sequence-types', 'a-3-control-sequence-types'],
  ['supporting-types', 'a-4-supporting-types'],
  ['operation-registry', 'b-operation-registry'],
  ['law-index', 'c-law-index'],
  ['test-vectors', 'd-test-vectors'],
  ['canonical-binary-encoding', 'e-canonical-binary-encoding'],
  ['cryptographic-constructions', 'f-cryptographic-constructions'],
  ['assignments-and-pinned-inputs', 'execution'],
  ['observations-and-progress', 'networking'],
  ['entity-lifecycles', 'lifecycle-status'],
  ['custody-suites', 'suites'],
  ['key-epochs-and-rotation', 'key-epochs'],
  ['operation-Client.EnrollmentStatus', 'member-certificate-recovery'],
]);

function previousAnchor(id) {
  const alias = previousAnchors.get(id);
  return alias ? ` id="${alias}"` : '';
}

function renderOperations(ids) {
  const rows = operations.map(({ group, name, number, id, path, evidence, changes, effects, kind, filters }) => {
    const hex = '0x' + id.toString(16).padStart(8, '0');
    const proposal = changes !== null;
    const context = filters.includes('Admission');
    const label = kind === 'Exchange' ? 'No direct write'
      : filters.includes('Proposal') && filters.includes('Leader-generated') ? 'Proposal or leader-generated' : kind;
    const proof = context ? evidence + ' + <a href="#signing-context">admission digest</a>' : evidence;
    const rules = proposal ? changes.map(rule => {
      if (!changeRules.has(rule)) throw new Error('Unknown transformation ' + rule);
      return `<a href="#${changeRules.get(rule)}">${rule}</a>`;
    }).join(', ') || 'Unchanged' : '—';
    const key = `${group}.${name}`;
    const anchor = 'operation-' + key;
    const source = path.startsWith('protocols/') ? modelBlock(path.slice(0, -3), 'operation ' + name) : '';
    return `<details id="${anchor}" data-group="${group}" data-rules="${filters.join(',')}">
<summary><code${previousAnchor(anchor)}>${group}.<wbr>${name}</code><span>${number} · ${hex}</span><span>${label}</span></summary>
<div class="operation-body">
<p>${inline(effects, ids)}</p>
${proof ? `<p><strong>Proof</strong> ${proof}</p>` : ''}
${proposal ? `<p><strong>Changes</strong> ${rules}</p>` : ''}
<p><a href="#${anchor}">Link to operation</a> · <a href="../datamodel/${path}">Data model</a></p>
${source ? `<pre data-bunait><code>${escapeHtml(source)}</code></pre>` : ''}
</div></details>`;
  });
  return `<div class="operation-index">
<div class="index-filters" hidden>
  <input type="search" aria-label="Search operations" placeholder="Search names, IDs and rules">
  <select aria-label="Operation partition"><option value="">All partitions</option><option>Client</option><option>Cluster</option><option>System</option><option>Control</option></select>
  <select aria-label="Write rule"><option value="">All rules</option>
    <option value="Proposal">Proposals</option><option value="Leader-generated">Leader-generated</option>
    <option value="Exchange">No direct write</option><option value="System">System writes</option>
    <option value="Control decision">Control decisions</option>
    <option value="Unchanged">Unchanged proposals</option>
    ${[...changeRules.keys()].map(rule => `<option>${rule}</option>`).join('')}
    <option value="Admission">Admission digest</option>
  </select>
  <output aria-live="polite"></output>
</div>
<div class="operation-list" role="region" aria-label="Operation registry" tabindex="0">
${rows.join('\n')}
</div>
</div>`;
}

// The catalogue and the snippets use the same formatted Bunait declarations.
function modelReference() {
  const groups = { entity: [], event: [], control: [], supporting: [] };
  const names = new Set();
  function read(path, group, partition) {
    const source = readFileSync(join(here, '../datamodel', path), 'utf8');
    for (const item of declarations(source)) {
      if (!item.name) continue;
      const { name, lines } = item;
      if (names.has(name)) throw new Error('Duplicate reference name ' + name);
      names.add(name);
      const fields = lines.filter(line => !line.trimStart().startsWith('//'));
      const [header] = fields;
      const type = { name, path, source: lines.join('\n') };
      // Only roots of the three entity modules participate in the entity
      // number space. Block@R1, for example, is a record in the log format.
      const root = partition && header.match(/^type \w+@R(\d+)\b/);
      const split = fields.some(line => /\[redact\]\s*$/.test(line));
      if (!root) {
        if (partition && split) throw new Error('Redaction outside an entity in ' + path);
        groups[group].push(type);
        continue;
      }
      const keys = fields.map(line => line.match(/^    \w+@\d+: ([\w.]+) \[key\]\s*$/)).filter(Boolean);
      const singleton = header.endsWith('[singleton] {');
      if (keys.length !== (singleton ? 0 : 1)) throw new Error('Invalid key declaration for ' + name);
      const key = singleton ? 'Singleton' : keys[0][1];
      groups.entity.push({ ...type, number: Number(root[1]), partition, key, split });
    }
  }
  for (const [module, partition] of [['entities/core', 'Core'], ['entities/reported', 'Reported'], ['control', 'Control']]) {
    for (const file of readdirSync(join(here, '../datamodel', module)).sort()) {
      if (!file.endsWith('.dm')) continue;
      const group = partition === 'Control' || file === 'root_bundle.dm' ? 'control' : 'supporting';
      read(module + '/' + file, group, partition);
    }
  }
  for (const file of ['protocols/common', 'block/block', 'block/outer_block', 'wire/core_stream', 'wire/authority']) {
    read(file + '.dm', 'event');
  }
  read('wire/control_sequence.dm', 'control');
  read('materialised/authorisation.dm', 'supporting');
  for (const types of Object.values(groups)) {
    types.sort((a, b) => a.number ? a.number - b.number : a.name.localeCompare(b.name, 'en'));
  }
  const numbers = new Set(groups.entity.map(type => type.number));
  if (numbers.size !== groups.entity.length) throw new Error('Duplicate entity type number');
  return { groups, names };
}

function renderTypes(group) {
  const entries = model.groups[group].map(({ name, path, source, number, partition, key, split }) => {
    const label = partition
      ? `<span>${number}</span><code>${name}</code><span>${partition}</span><span>${key}${split ? ' · Split' : ''}</span>`
      : `<code>${name}</code>`;
    // Link field types to the complete declaration, preserving module qualifiers
    // in the source and avoiding copies of shared or recursive definitions.
    const refs = new Set();
    for (const [, field] of source.matchAll(/^ +\w+@\d+: (?:\?|\[\d*\])*(?:[a-z]+\.)?([A-Z]\w*)/gm)) {
      if (model.names.has(field)) refs.add(field);
    }
    for (const [, members] of source.matchAll(/: (?:\?|\[\])*oneof \{([^{}]*)\}/g)) {
      for (const [, variant] of members.matchAll(/\b([A-Z]\w*)(?:\.\w+)?@\d+/g)) {
        if (model.names.has(variant)) refs.add(variant);
      }
    }
    refs.delete(name);
    const links = [...refs].map(type => `<a href="#type-${type}">${type}</a>`);
    return `<details id="type-${name}" data-group="${partition || group}">
<summary>${label}</summary>
<div class="type-body"><a href="../datamodel/${path}">${path}</a>
${bunaitView(source, [])}
${links.length ? 'Field types · ' + links.join(', ') : ''}</div>
</details>`;
  });
  const select = group === 'entity'
    ? '<select aria-label="Entity model"><option value="">All entities</option><option>Core</option><option>Reported</option><option>Control</option></select>' : '';
  return `<div class="type-index">
<div class="index-filters" hidden>
  <input type="search" aria-label="Search ${group} types" placeholder="Search types and fields">
  ${select}<output aria-live="polite"></output>
</div>
<div class="type-list" role="region" aria-label="${group} types" tabindex="0">
${entries.join('\n')}
</div></div>`;
}

function renderLawIndex(owners) {
  const rows = owners.map(({ name, kind, path, laws }) => {
    const entries = laws.map(({ level, tag, source }) => {
      const label = tag === 'key' ? (level === 'entity' ? 'Key uniqueness' : 'Key immutability')
        : tag === 'singleton' ? 'Singleton identity'
        : tag === 'transitions' ? 'Enum transitions' : 'Law ' + tag;
      return `<div data-level="${level}"><span>${level} · ${label}</span>
<pre data-bunait><code>${escapeHtml(source)}</code></pre></div>`;
    });
    return `<details data-kind="${kind}">
<summary><code>${name}</code> <span>${kind} · <b>${laws.length}</b></span></summary>
<a href="../datamodel/${path}">${path}</a>
${entries.join('\n')}
</details>`;
  });
  return `<div class="law-index">
<div class="index-filters" hidden>
  <input type="search" aria-label="Search law declarations" placeholder="Search names and law text">
  <select aria-label="Law owner"><option value="">All owners</option><option value="Entity">Entities</option><option value="Operation">Operations</option><option value="Other">Other declarations</option></select>
  <select aria-label="Law level"><option value="">All levels</option><option value="value">Value</option><option value="instance">Instance</option><option value="entity">Entity</option><option value="global">Global</option><option value="access">Access</option></select>
  <output aria-live="polite"></output>
</div>
<div class="law-list" role="region" aria-label="Laws by declaration" tabindex="0">
${rows.join('\n')}
</div>
</div>`;
}

const figures = new Map();
for (const file of ['block-examples.html', 'authority-example.html', 'proof-example.html']) {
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
    const numbered = block.text.match(/^((?:\d+|[A-Z](?=\.))(?:\.\d+)*)\.? (.*)$/);
    block.number = numbered ? numbered[1] : '';
    block.title = numbered ? numbered[2] : block.text;
    block.appendix = block.level === 2 && /^[A-Z]$/.test(block.number);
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
    const id = href.slice(1);
    const declaration = id.startsWith('type-') && model.names.has(id.slice(5));
    if (href.startsWith('#') && !ids.has(id) && !figures.has(id) && !declaration && !operationIds.has(id)) {
      throw new Error(`unknown section reference ${href}`);
    }
    if (label === '§') {
      const target = ids.get(id);
      if (!target?.number) throw new Error(`expected a numbered section for ${href}`);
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

// A snippet uses formatted source from the same checkout as the registry.
// Include only the named dependencies, so no model fetch is needed on file://.
function snippetSource(reference) {
  const [file, name] = reference.split(':');
  const source = readFileSync(join(here, '../datamodel/entities/core', file + '.dm'), 'utf8').trimEnd();
  if (!name) return source;
  const declaration = source.split(/\n\n+/).find(part =>
    new RegExp('^(type|enum|scalar) ' + name + '\\b', 'm').test(part));
  if (!declaration) throw new Error('Unknown declaration ' + reference);
  return declaration;
}

function bunaitView(source, library) {
  return '<bunait-view hide="laws comments"><pre><code>' + escapeHtml(source)
    + '</code></pre><template>' + escapeHtml(library.join('\n\n')) + '</template></bunait-view>';
}

// Use the same expandable header and body declarations in both views.
function writeView(name) {
  const model = ['protocols/common', 'block/block'].flatMap(file =>
    declarations(readFileSync(join(here, '../datamodel', file + '.dm'), 'utf8')));
  function source(type) {
    const matches = model.filter(item => item.name === type);
    if (matches.length !== 1) throw new Error('Expected one declaration of ' + type);
    // The viewer resolves references by local name.
    return matches[0].lines.join('\n').replace(/(: )block\.(?=\w+)/g, '$1');
  }
  const types = name === 'ProposedWrite' ? ['ProposalHeader', 'ProposedMutation'] : ['EventHeader', 'StoredMutation'];
  return bunaitView(source(name),
    [...types, 'AuthorKind', 'MutationHeader', 'MutationKind', 'MutationBody'].map(source));
}

// The closing brace of a formatted block has the same indent as its header.
function modelBlock(file, header) {
  const lines = readFileSync(join(here, '../datamodel', file + '.dm'), 'utf8').split(/\r?\n/);
  const pattern = new RegExp('^ *' + header + '(@\\d+)? \\{$');
  const start = lines.findIndex(line => pattern.test(line));
  if (start < 0 || lines.slice(start + 1).some(line => pattern.test(line))) {
    throw new Error(`Expected one ${header} block in ${file}`);
  }
  const indent = lines[start].match(/^ */)[0];
  const end = lines.indexOf(indent + '}', start + 1);
  if (end < 0) throw new Error(`Unclosed block ${header} in ${file}`);
  return lines.slice(start, end + 1).map(line => line.slice(indent.length)).join('\n');
}

function renderBlock(block, ids) {
  switch (block.type) {
    case 'heading': {
      const label = block.appendix ? `Appendix ${block.number}` : block.number;
      const number = label ? `<span class="secno">${label}</span>` : '';
      return `<h${block.level} id="${block.id}">${number}<span class="title"${previousAnchor(block.id)}>${inline(block.title, ids)}</span><a class="self" href="#${block.id}" aria-label="Link to this section">§</a></h${block.level}>`;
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
      const types = block.text.match(/^\{\{modelTypes (entity|event|control|supporting)\}\}$/);
      if (types) return renderTypes(types[1]);
      if (block.text === '{{operationRegistry}}') return renderOperations(ids);
      if (block.text === '{{lawIndex}}') return renderLawIndex(owners);
      const write = block.text.match(/^\{\{write (ProposedWrite|WriteEvent)\}\}$/);
      if (write) return writeView(write[1]);
      const access = block.text.match(/^\{\{access ([\w.@]+)\}\}$/);
      if (access) {
        const matches = owners.filter(owner => owner.name === access[1]);
        if (matches.length !== 1) throw new Error('Expected one law owner ' + access[1]);
        const rules = matches[0].laws.filter(law => law.level === 'access');
        if (!rules.length) throw new Error('Missing access laws on ' + access[1]);
        const source = rules.map(rule => rule.source.replace(/^/gm, '    ')).join('\n');
        return '<pre data-bunait><code>laws access {\n' + escapeHtml(source) + '\n}</code></pre>';
      }
      const excerpt = block.text.match(/^\{\{bunait-block ([\w/]+) ((?:laws|operation|type) \w+)\}\}$/);
      if (excerpt) {
        const source = modelBlock(excerpt[1], excerpt[2]);
        return '<pre data-bunait><code>' + escapeHtml(source) + '</code></pre>';
      }
      const snippet = block.text.match(/^\{\{bunait ([\w: ]+)\}\}$/);
      if (snippet) {
        const [source, ...library] = snippet[1].split(/\s+/).map(snippetSource);
        return bunaitView(source, library);
      }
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
      const kind = block.appendix ? 'chapter appendix' : block.number ? 'chapter' : 'front';
      out.push(`<section class="${kind}"${block.number === 'A' ? ' id="appendices"' : ''}>`);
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
    if (block.number === 'A') {
      items.push({ link: '<span class="toc-divider">Appendices</span>', children: [] });
    }
    const link = `<a href="#${block.id}"><span class="n">${block.number}</span><span class="t">${inline(block.title, ids)}</span></a>`;
    if (block.level === 2) items.push({ link, children: [] });
    else items[items.length - 1].children.push(`<li>${link}</li>`);
  }
  return items
    .map(({ link, children }) => `<li>${link}${children.length ? `<ol>${children.join('')}</ol>` : ''}</li>`)
    .join('\n');
}

const { meta, body } = splitFrontMatter(readFileSync(join(here, 'spec.md'), 'utf8'));
const owners = lawIndex(join(here, '../datamodel'));
const families = permissions(readFileSync(join(here, '../datamodel/entities/core/authz.dm'), 'utf8'));
const model = modelReference();
const entityCount = partition => model.groups.entity.filter(type => type.partition === partition).length;
const blocks = parseBlocks(body
  .replaceAll('{{operationCount}}', String(operations.length))
  .replaceAll('{{permissionCount}}', String(families.reduce((n, f) => n + f.count, 0)))
  .replaceAll('{{permissionFamilies}}', String(families.length))
  .replaceAll('{{lawCount}}', String(owners.reduce((n, o) => n + o.laws.length, 0)))
  .replaceAll('{{coreTypes}}', String(entityCount('Core')))
  .replaceAll('{{reportedTypes}}', String(entityCount('Reported')))
  .replaceAll('{{controlTypes}}', String(entityCount('Control')))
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
