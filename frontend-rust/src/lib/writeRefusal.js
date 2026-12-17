// The refusal of a write, as the browser reads it. A refused write is
// answered with one class of refusal, which states identities and paths and
// no sentence: the sentences are made here.
import {laws} from './lawTable.js';

export const MALFORMED = 'malformed', GROUP = 'group', ACCESS = 'access', STALE = 'stale', LAWS = 'laws', BUSY = 'busy';

// The rules of GroupRule that a page reads.
export const RULE_UNCHANGED = 4, RULE_MOVE_REFERRERS_DIFFER = 15, RULE_MOVE_MUTATIONS_DIFFER = 16;

const MALFORMED_TEXT = {
    1: 'The write states no operation group that the primary takes.',
    2: 'The write states no mutation.',
    3: 'A mutation has a header that is not one of its kind.',
    4: 'A mutation has a body that is not the entity its header names.',
    5: 'The write states an entity twice.',
    6: 'A value is not of its type.',
};

const RULE_TEXT = {
    1: 'This entity type and kind of mutation is not written through a write.',
    2: 'A create states that the entity is built in, which only the primary states.',
    3: 'A create states a volume id, which only a move states.',
    4: 'The update changes nothing.',
    5: 'The primary does not hold the content the asset names. Upload it again.',
    6: 'A write of a node changes its name, its status, its release, its proxy release and its profile, and an accept also the time of the enrolment.',
    7: 'A write moves a member between normal and draining or evicts it, or answers a request for enrolment once. The node of the primary keeps its status.',
    8: 'A deployment must be stopped before it is deleted.',
    9: 'A node invite is created with the hash of its token, no use and no revocation.',
    10: 'Deployments are still placed on this node. Delete them or place them on another node before you evict it.',
    11: 'The release and the proxy release of a node change while the node is a member.',
    12: 'An agent link is created with the hash of its token, no use, no revocation and an expiry within a year.',
    13: 'The mutations are not those of a move.',
    14: 'The destination is the space the object is in.',
    15: 'What references the object changed. Review it and try again.',
    16: 'The mutations of the write are not the move it states.',
    17: 'Nothing moves to the system space.',
    18: 'A deployment must be stopped before it is moved.',
    19: 'A deployment pins a version that is not the current one. Roll it to the current version and repeat the move.',
    20: 'A value named by a cluster setting cannot leave the global space.',
    21: 'The content of the asset is not on the primary.',
    22: 'A system secret does not move.',
    23: 'Disable Backup and wait for large assets to migrate locally before changing the large asset S3 configuration.',
    24: 'Secrets are locked.',
    25: 'The certificate of the web listener must contain a PEM certificate chain and private key.',
    26: 'A listener the settings name cannot be bound.',
    40: 'The mutations are not one secret that states its value, with the deployments and certificate pins updated with it.',
    41: 'The mutations are not updates of secrets that state no value.',
    42: 'The mutations are not updates the group of viewed updates takes.',
    43: 'The update changes more than the one change its entity takes.',
    44: 'A name has no space around it, and the time of a session is in whole seconds.',
    45: 'The request of the agent is past its time limit. Ask the agent to request a session again.',
    46: 'The mutations are not the approval or the rejection of a user.',
    47: 'An approval makes a locked user active and gives grants to that user alone, and a user in recovery is given none. A rejection is of a user who was not approved, and gives no grant.',
    48: 'The mutations are not the report of a node.',
    49: 'A node reports its underlay address, its WireGuard key, its host addresses, its machine and the release it runs, and changes nothing else.',
    50: 'A node states its underlay address, its WireGuard key in its canonical form and its host addresses in order.',
    51: 'The underlay address is of another address family than the other members.',
};

const ACCESS_TEXT = 'Access denied: you do not have permission for this, or something it names does not exist.';
const STALE_TEXT = 'It changed since this page read it. Review the current state and try again.';
const BUSY_TEXT = 'The server is busy and did not apply this change. Try again in a moment.';

const lawKey = (l) => [l.module, l.level, l.owner, l.ownerN, l.kind, l.n].map(Number).join('.');

// lawName is the name of a law as the data model writes it, and its
// identity: ["Deployment.volume_held_once", "core.entity.Deployment@R1.13"]. A law the
// data model implies and does not name (a key, the
// transitions of an enum) is named by its identity. A law the table does not
// hold is named by its numbers.
export function lawName(identity) {
    const known = laws[lawKey(identity)];
    return known ? [known[1] || known[0], known[0]] : [`law ${lawKey(identity)}`, lawKey(identity)];
}

const STEP = {1: (s) => `.${s.n}`, 2: (s) => `[${s.n}]`, 3: (s) => `{${s.key?.length ? new TextDecoder().decode(s.key) : s.n}}`, 4: (s) => `|${s.n}`};

// pathText writes a path by the tags of the data model: .2 a field, [0] a
// position, {key} a map key, |3 an alternative of a union.
export const pathText = (path) => (path?.steps || []).map((s) => (STEP[s.kind] || (() => '?'))(s)).join('').replace(/^\./, '');

const sentenceOfLaw = (v) => {
    const [name] = lawName(v.law);
    const paths = (v.paths || []).map(pathText).filter(Boolean);
    return paths.length ? `${name} (at ${paths.join(', ')})` : name;
};

// refusalOf reads the refusal of a write: its class, what the class states,
// and a sentence for a page that has none of its own.
export function refusalOf(operationError) {
    const v = operationError?.rejection?.value || {};
    if (v.malformed) return {class: MALFORMED, reason: v.malformed.reason, text: MALFORMED_TEXT[v.malformed.reason] || 'The write is malformed.'};
    if (v.group) return {class: GROUP, rule: v.group.rule, entities: v.group.entities || [], mutations: v.group.mutations || [], text: RULE_TEXT[v.group.rule] || `The write is refused by rule ${v.group.rule} of its operation group.`};
    if (v.access) return {class: ACCESS, items: v.access.items || [], text: ACCESS_TEXT};
    if (v.stale) return {class: STALE, mutations: v.stale.mutations || [], text: STALE_TEXT};
    if (v.busy) return {class: BUSY, text: BUSY_TEXT};
    const violations = (v.laws?.mutations || []).flatMap((m, mutation) => (m.violations || []).map((violation) => ({mutation, ...violation})));
    const names = [...new Set(violations.map(sentenceOfLaw))];
    const text = names.length ? `The write breaks ${names.length === 1 ? 'a rule' : 'these rules'}: ${names.join('; ')}.` : 'The write is refused. Check the values and referenced items.';
    return {class: LAWS, violations, truncated: !!v.laws?.truncated, text};
}

// WriteRefused is the error of a write that the primary refused.
export class WriteRefused extends Error {
    constructor(operationError) {
        const refusal = refusalOf(operationError);
        super(refusal.text);
        this.name = 'WriteRefused';
        this.refusal = refusal;
    }
}

// refusedBy says whether an error is the refusal of a write by a rule of its
// operation group.
export const refusedBy = (error, rule) => error?.refusal?.class === GROUP && error.refusal.rule === rule;

// breaksLaw says whether an error is the refusal of a write for a law, by
// the name of the law: breaksLaw(e, "Deployment.volume_held_once").
export const breaksLaw = (error, name) => error?.refusal?.class === LAWS && error.refusal.violations.some((v) => lawName(v.law)[0] === name);
