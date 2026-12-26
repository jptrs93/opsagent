// Optional parity check for the Node-only indexer against the Bunait compiler.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { lawIndex, permissions } from './laws.mjs';

const model = fileURLToPath(new URL('../datamodel/', import.meta.url));
const bunait = process.env.BUNAIT || join(model, '../../bunait-dsl/target/debug/bunait');
const run = command => execFileSync(bunait, [command, model], { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });

const expected = run('laws').split('\n')
  .filter(line => /^[\w/]+\.(value|instance|entity|global|access)\./.test(line))
  .filter(line => !/^(storage|proposed)\./.test(line))
  .map(line => line.split(' ')[0]);
const indexed = lawIndex(model).flatMap(owner => owner.laws.map(law =>
  [owner.module, law.level, owner.name, law.tag].join('.')));
assert.deepEqual(indexed.sort(), expected.sort());

const families = JSON.parse(run('inspect'))
  .filter(doc => doc.module === 'entities/core')
  .flatMap(doc => doc.definitions)
  .filter(d => d.body.kind === 'Enum' && /^Authz\w+Permission$/.test(d.name))
  .map(d => ({ name: d.name, count: d.body.members.length }));
const declared = permissions(readFileSync(join(model, 'entities/core/authz.dm'), 'utf8'));
const byName = (a, b) => a.name.localeCompare(b.name, 'en');
assert.deepEqual(declared.sort(byName), families.sort(byName));
console.log('Matched', indexed.length, 'law identifiers and', families.length, 'permission families.');
