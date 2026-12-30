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

const definitions = JSON.parse(run('inspect')).flatMap(doc => doc.definitions);
const families = definitions
  .filter(d => d.body.kind === 'Enum' && /^Authz\w+Permission$/.test(d.name))
  .map(d => ({ name: d.name, count: d.body.members.length }));
const declared = permissions(readFileSync(join(model, 'entities/core/authz.dm'), 'utf8'));
const byName = (a, b) => a.name.localeCompare(b.name, 'en');
assert.deepEqual(declared.sort(byName), families.sort(byName));
// Each permission family belongs to exactly one scope. Its wire refusal
// tag must identify the same family as the corresponding grant rule.
function alternatives(type, field) {
  const definition = definitions.find(d => d.name === type);
  const member = definition.body.members.find(m => m.name === field);
  return member.ty.value.alternatives.map(a => ({ tag: a.tag, name: a.ty.value.name }));
}

const rules = ['ClusterRule', 'SpaceRule'].flatMap(type => alternatives(type, 'kind'));
const scoped = rules.map(({ tag, name }) => ({ tag, name: name.replace(/Rule$/, 'Permission') }));
assert.deepEqual(scoped.map(p => p.name).sort(), families.map(f => f.name).sort());
const refusals = alternatives('AccessRejection.AccessRejectionItem', 'permission')
  .map(({ tag, name }) => ({ tag, name: name.replace(/^core\./, '') }));
assert.deepEqual(scoped.sort(byName), refusals.sort(byName));

console.log('Matched', indexed.length, 'law identifiers and', families.length, 'permission families.');
