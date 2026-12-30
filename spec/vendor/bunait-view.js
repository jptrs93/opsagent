// Bunait DSL · read-only views of formatted .dm snippets. MIT.
(() => {
  'use strict';

  // Keep strings and comments intact, including any tags or braces in prose.
  const tokens = /\/\/.*|"(?:\\.|[^"\\])*"|@[A-Z]?\d+|@[RM]\b|[a-zA-Z_]\w*|\d+|&&|\|\||->|[!=<>]=|\s+|./gu;
  const keywords = /^(type|enum|scalar|decorator|oneof|map|reserve|laws|prose|assert|forbid|unique|immutable|on|where|protocol|operation|messages|transitions|import|is|in|all|any|none|absent|present)$/;
  const primitive = /^(bool|string|bytes|uuid|u8|[ui]32|[ui]64|f32|f64)$/;

  // A top-level declaration starts at column zero. Its documentation belongs
  // to it even when the declaration itself is hidden by the roots filter.
  function declarations(source) {
    const result = [];
    let docs = [];
    for (const line of source.trimEnd().split(/\r?\n/)) {
      if (line.startsWith('//')) {
        docs.push(line);
      } else if (/^\S/.test(line) && !line.startsWith('}')) {
        const head = /^(type|enum|scalar|id|decorator)\s+(\w+)(@[A-Z])?/.exec(line);
        result.push({
          name: head?.[2],
          child: !!head && !['@R', '@M'].includes(head[3]),
          law: line.startsWith('laws '),
          lines: [...docs, line],
        });
        docs = [];
      } else if (line.trim() && result.length) {
        result.at(-1).lines.push(line);
      }
    }
    return result;
  }

  function project(declaration, hidden) {
    const lines = [];
    let skip = 0;
    for (const [index, line] of declaration.lines.entries()) {
      const words = line.match(tokens);
      if (skip || (hidden.has('laws') && /^\s*laws\s/.test(line))) {
        for (const word of words) {
          if (word === '{') skip++;
          if (word === '}') skip--;
        }
        continue;
      }
      if (hidden.has('tags') && /^\s*reserve\s/.test(line)) continue;
      if (hidden.has('comments') && /^\s*\/\//.test(line)) continue;
      // Preserve token positions so that toggling tags keeps references open.
      const visible = words.map(word => hidden.has('tags') && word.startsWith('@') ? '' : word);
      lines.push({ index, words: visible });
    }
    return lines;
  }

  function element(tag, text, className) {
    const node = document.createElement(tag);
    if (text) node.textContent = text;
    if (className) node.className = className;
    return node;
  }

  function colour(words, i) {
    const word = words[i];
    if (words[i - 1] === '[' && words[i + 1] === ']' && /^[a-z_]/.test(word)) return 'annotation';
    if (words[i - 2] === 'laws') return 'level';
    if ((words[i + 1]?.startsWith('@') || words[i + 1] === '') && /^[a-z_]/.test(word)) return 'name';
    if (keywords.test(word)) return 'keyword';
    if (word.startsWith('@')) return 'tag';
    if (word.startsWith('//')) return 'comment';
    if (word.startsWith('"')) return 'string';
    if (/^(\d+|true|false)$/.test(word)) return 'literal';
    if (/^(&&|\|\||->|[!=<>]=)$/.test(word)) return 'operator';
    if (primitive.test(word) || /^[A-Z]/.test(word)) return 'type';
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = { declarations, project, colour };
    return;
  }

  // Keep leading spaces in the source. Wrapped text lines up under the
  // statement, even inside a declaration opened several levels deep.
  function sourceLine(words) {
    const row = element('span', null, 'line');
    const indent = words[0]?.match(/^ +/)?.[0].length || 0;
    row.style.setProperty('--indent', indent + 'ch');
    if ((words.includes('enum') || words.includes('oneof')) && words.includes('{') && words.includes('}')) {
      row.classList.add('choice');
    }
    return row;
  }

  // The formatter decides which choices may be compact. Split only those
  // lines, keeping the original separators and any interactive references.
  function groupMembers(row) {
    const nodes = [...row.childNodes];
    const start = nodes.findIndex(n => n.textContent === '{');
    const close = nodes.findIndex(n => n.textContent === '}');
    const parts = document.createDocumentFragment();
    let member;
    for (let i = start + 1; i < close; i++) {
      const node = nodes[i];
      if (i === start + 1 || i === close - 1 || node.textContent === '|'
          || nodes[i - 1].textContent === '|' || nodes[i + 1].textContent === '|') {
        parts.append(element('span', node.textContent, 'separator'));
        node.remove();
        member = null;
      } else {
        if (!member) {
          member = element('span', null, 'member');
          parts.append(member);
        }
        member.append(node);
      }
    }
    nodes[close].before(parts);
  }

  // Measure the rendered width, including indentation, tags and buttons.
  // Changing layout keeps focus and expanded references intact.
  function fitChoices(code) {
    const choices = [...code.querySelectorAll('.choice')];
    for (const row of choices) row.classList.remove('stacked');
    const tooWide = choices.filter(row => row.scrollWidth > row.clientWidth);
    for (const row of tooWide) row.classList.add('stacked');
  }

  const widths = new WeakMap();
  const observer = new ResizeObserver(entries => {
    for (const { target, contentRect } of entries) {
      if (widths.get(target) === contentRect.width) continue;
      widths.set(target, contentRect.width);
      fitChoices(target);
    }
  });

  function layout(code) {
    const rows = code.querySelectorAll('.choice');
    if (!rows.length) return;
    for (const row of rows) groupMembers(row);
    observer.observe(code);
    fitChoices(code);
  }

  function appendToken(row, words, i) {
    const kind = colour(words, i);
    row.append(kind ? element('span', words[i], kind) : words[i]);
  }

  function highlight(code) {
    const fragment = document.createDocumentFragment();
    for (const line of code.textContent.split(/\r?\n/)) {
      const words = line.match(tokens) || [];
      const row = sourceLine(words);
      for (let i = 0; i < words.length; i++) appendToken(row, words, i);
      if (fragment.childNodes.length) fragment.append('\n');
      fragment.append(row);
    }
    code.replaceChildren(fragment);
    code.classList.add('bunait-source');
    layout(code);
  }

  function mount(view) {
    const code = view.querySelector('pre code');
    const main = declarations(code.textContent);
    if (!main.length) return;
    const extra = view.querySelector('template')?.content.textContent || '';
    const all = [...main, ...declarations(extra)];
    const library = new Map(all.filter(item => item.name).map(item => [item.name, item]));
    const hidden = new Set((view.getAttribute('hide') || '').split(/\s+/));
    const expanded = new Set();
    const conditional = [];
    const controls = element('div', null, 'controls');
    controls.setAttribute('role', 'group');
    controls.setAttribute('aria-label', 'Bunait view options');

    const toggle = element('button', 'Expand all', 'toggle');
    toggle.type = 'button';
    const hasOpenReference = () => code.querySelector('[data-ref][aria-expanded=true]');
    toggle.onclick = () => {
      const open = !hasOpenReference();
      expanded.clear();
      render(open);
    };

    function renderDeclaration(item, path, parents, openAll) {
      const block = element('span', null, 'declaration');
      for (const control of conditional) {
        if (item.lines.some(line => control.pattern.test(line))) control.label.hidden = false;
      }
      for (const { index, words } of project(item, hidden)) {
        const row = sourceLine(words);
        block.append(row);
        for (let i = 0; i < words.length; i++) {
          const word = words[i];
          const target = library.get(word);
          if (!target || parents.has(target) || words[i - 1] === '.') {
            appendToken(row, words, i);
            continue;
          }
          const key = path + '/' + index + '.' + i;
          if (openAll) expanded.add(key);
          const button = element('button', word);
          // Keep a key reference such as Space.id together, with the
          // disclosure mark after the field name.
          if (words[i + 1] === '.' && /^[a-z_]\w*$/.test(words[i + 2] || '')) {
            button.append('.' + words[i + 2]);
            i += 2;
          }
          button.type = 'button';
          button.dataset.ref = key;
          button.setAttribute('aria-expanded', expanded.has(key));
          button.title = (expanded.has(key) ? 'Collapse ' : 'Expand ') + word;
          button.onclick = () => {
            if (!expanded.delete(key)) expanded.add(key);
            render();
            code.querySelector('[data-ref="' + key + '"]').focus({preventScroll: true});
          };
          row.append(button);
          if (expanded.has(key)) {
            block.append(renderDeclaration(target, key, new Set([...parents, target]), openAll));
          }
        }
      }
      return block;
    }

    function render(openAll = false) {
      code.replaceChildren();
      for (const control of conditional) control.label.hidden = true;
      for (const [i, item] of main.entries()) {
        if (item.child && hidden.has('children')) continue;
        if (item.law && hidden.has('laws')) continue;
        code.append(renderDeclaration(item, String(i), new Set([item]), openAll));
      }
      toggle.hidden = !code.querySelector('[data-ref]');
      toggle.textContent = hasOpenReference() ? 'Collapse all' : 'Expand all';
      layout(code);
    }

    function option(name, label, pattern) {
      const input = element('input');
      input.type = 'checkbox';
      input.checked = !hidden.has(name);
      input.onchange = () => {
        if (input.checked) hidden.delete(name);
        else hidden.add(name);
        render();
      };
      const control = element('label');
      control.append(input, label);
      controls.append(control);
      if (pattern) conditional.push({label: control, pattern});
    }

    const lines = all.flatMap(item => item.lines);
    if (lines.some(line => /@\w/.test(line))) option('tags', 'Tags');
    if (lines.some(line => /^\s*laws\s/.test(line))) option('laws', 'Laws');
    option('comments', 'Comments', /^\s*\/\//);
    if (main.some(item => item.child) && main.some(item => !item.child)) option('children', 'Children');
    controls.append(toggle);
    view.prepend(controls);
    render();
  }

  for (const view of document.querySelectorAll('bunait-view')) mount(view);

  // Large indexes can have hundreds of folded excerpts. Only decorate
  // their contents the first time a reader opens the disclosure.
  for (const code of document.querySelectorAll('pre[data-bunait] code')) {
    const closed = code.closest('details:not([open])');
    if (!closed) highlight(code);
    else closed.addEventListener('toggle', () => highlight(code), { once: true });
  }
})();
