# Law review

A page to go through every law of the data model, one at a time, and answer
each.

Read the [independent review and recommendations](codex-review.md) for the
main product decisions, wording suggestions and results of the December 15
probe runs.

## Run

```sh
python3 datamodel/review/server.py
```

Open http://127.0.0.1:8765/. A port may be given as the one argument. The
server needs Python 3 and nothing else. It listens on the loopback address
alone.

## The stack

The stack holds, in this order:

- **Open points.** Rules that should exist and do not, access checks that
  should not be access, rules to remove, and unclear points. An open point
  leaves the stack when its answer is applied. `answered.json` keeps it, with
  the answer and what was done.
- **Access laws.** Each `laws access` law of a root and of an operation, with
  the files of the Rust primary that decide it and whether that code was read.
  The Rust primary asks the permissions that the laws name. The Go primary
  asks the verbs and entity kinds of before.
- **Laws the audit flags.** The laws that the register
  (`docs/future-work/rust-primary-law-register.md`) assesses as Conflict, Gap,
  Partial or Outside.
- **Laws the audit found implemented.** The rest, in the sections of the
  register.

An item shows the model text, Claude's interpretation, the December 14 audit
where available and the reviewers' comments. The audit describes an earlier
revision. Some of its findings have since been addressed.

## Second opinions

[Codex review](http://127.0.0.1:8765/?codex) includes answered cards.
[Proposed changes](http://127.0.0.1:8765/?codex=changes) limits that view to
Change and Remove. To open a specific comment, supply its card ID, for
example [UserInvite.never_deleted](http://127.0.0.1:8765/?codex=entities/core.instance.UserInvite@R28.4).

Codex comments are advisory. They leave the answer hash and the original
agreement buttons unchanged. To adopt a suggestion from Codex, record it
in your comment.

## Answers

Each answer is saved at once to `responses.json` in this directory:

```json
{"responses": {"<item id>": {"decision": "approved", "comment": "", "hash": "…", "at": "…"}}}
```

A decision is `approved`, `declined`, `agreed` or empty. `agreed` means
agreement with the comment shown on the item. The id of a law is its identity.
The id of an open point starts with `open.`. The hash is that of the item when
it was answered. The page marks an item that changed after its answer.

`asks.py` holds, for an item that waits for the reader, what the reader is
asked to decide and what each answer means. The page shows it first on the
card and has a filter for the items with a question.

The page shows the unresolved items alone: an item that has an answer when
the page loads is left out, and the bar says how many are hidden. An item
answered during a visit stays until the next load, so the answer can be
changed. `?all` in the address shows every item.

An answer that Claude gave for the reader has `"by": "claude"`. The page
labels it, counts it apart and has a filter for it. An answer the reader
gives on the page replaces it and drops the mark.

## Files

- `codex.py` holds independent recommendations keyed like `asks.py`.
- `replies.py` holds the replies of Claude to those recommendations, with the same keys. A card shows the reply under the comment it answers.
- `asks.py` holds the original questions for the reader.
- `notes.py` — the open points, the comments, and the code behind each access
  law. Edited by hand.
- `purposes.py` — what each law is for, as Claude understands it. Edited by
  hand. The implied laws (keys, references, transitions) take theirs from a
  form at the end of the file.
- `build_items.py` — writes `items.json` from `e2e laws`, the `.dm` files, the
  register and the review files. Run it after the model or the notes change. It
  finds the tool as `laws_generate.sh` does (`E2E`).
- `items.json` — the generated stack.
- `answered.json` — the open points that were answered and applied.
- `server.py`, `index.html` — the page.
