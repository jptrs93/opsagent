// The index and worked examples quote the same formatted Bunait sources.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

export function permissions(source) {
  const families = [];
  for (const [, name, body] of source.matchAll(/^enum (Authz\w+Permission) \{([^}]*)\}/gm)) {
    const members = [...body.replace(/\/\/.*$/gm, '').matchAll(/(\w+)@\d+/g)];
    if (!members.length) throw new Error('Empty permission family ' + name);
    families.push({ name, count: members.length });
  }
  return families;
}

export function lawIndex(root) {
  const modules = readFileSync(join(root, 'model.root'), 'utf8');
  const owners = [];
  for (const [, module] of modules.matchAll(/^module ([\w/]+)@\d+$/gm)) {
    if (module === 'storage' || module === 'proposed') continue;
    for (const file of readdirSync(join(root, module), { recursive: true }).sort()) {
      if (!file.endsWith('.dm')) continue;
      const path = module + '/' + file;
      const lines = readFileSync(join(root, path), 'utf8').split(/\r?\n/);
      owners.push(...fileLaws(module, path, lines));
    }
  }
  return owners.sort((a, b) => a.name.localeCompare(b.name, 'en'));
}

function fileLaws(module, path, lines) {
  const owners = new Map();
  // A declaration can be nested in a field or a oneof. Its own name
  // and tag identify it regardless of the enclosing declaration.
  const parents = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trimStart();
    if (!line || line.startsWith('//')) continue;
    const indent = lines[i].length - line.length;
    const depth = indent / 4;
    const parent = parents[depth - 1];
    parents[depth] = line;

    const block = /^laws (\w+)(?: (\w+@G\d+))? \{$/.exec(line);
    const singleton = /^type (\w+@R\d+) \[singleton\] \{$/.exec(line);
    const key = line.endsWith('[key]');
    const transitions = line === 'transitions {' && /\benum /.test(parent);
    if (!block && !key && !transitions && !singleton) continue;

    const group = block?.[2];
    const declaration = singleton?.[1] || group || parent?.match(/\b(?:operation|type|scalar|enum|decorator) (\w+@[A-Z]?\d+)\b/)?.[1];
    if (!declaration) throw new Error('Missing law owner at ' + path + ':' + (i + 1));
    const protocol = parent?.startsWith('operation ') && parents[depth - 2].match(/^protocol (\w+)@/)[1];
    const name = protocol ? protocol + '.' + declaration : declaration;
    const entity = /@R\d+$/.test(name) && (module.startsWith('entities/') || module === 'control');
    const kind = protocol ? 'Operation' : entity ? 'Entity' : 'Other';
    if (!owners.has(name)) owners.set(name, { module, path, name, kind, laws: [] });
    const { laws } = owners.get(name);

    // A key declaration implies uniqueness and immutability. Enum
    // transitions also imply an instance law. Quote their defining source.
    if (singleton) {
      laws.push({ level: 'entity', tag: 'singleton', source: line });
      continue;
    }
    if (key) {
      laws.push({ level: 'entity', tag: 'key', source: line });
      laws.push({ level: 'instance', tag: 'key', source: line });
      continue;
    }
    const end = lines.indexOf(' '.repeat(indent) + '}', i + 1);
    if (end < 0) throw new Error('Unclosed block at ' + path + ':' + (i + 1));
    if (transitions) {
      laws.push({ level: 'instance', tag: 'transitions', source: lines.slice(i, end + 1).map(l => l.slice(indent)).join('\n') });
    } else {
      const level = block[1];
      for (let j = i + 1; j < end; j++) {
        const rule = lines[j].slice(indent + 4);
        if (!rule || rule.startsWith('//') || rule.startsWith('reserve @')) continue;
        const match = /^\w+@(\d+)\b/.exec(rule);
        if (!match) throw new Error('Unexpected law at ' + path + ':' + (j + 1));
        const last = rule.endsWith('}') ? j : lines.indexOf(' '.repeat(indent + 4) + '}', j + 1);
        if (last < j || last >= end) throw new Error('Unclosed law at ' + path + ':' + (j + 1));
        const source = lines.slice(j, last + 1).map(l => l.slice(indent + 4)).join('\n');
        laws.push({ level, tag: (level === 'access' ? 'A' : '') + match[1], source });
        j = last;
      }
    }
    i = end;
  }
  return [...owners.values()];
}
