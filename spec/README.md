# OpenDeploy state protocol specification

See [Specification next steps](next-steps.md) for the review findings,
open design questions and proposed order of work.

Edit [spec.md](spec.md), then render [index.html](index.html):

```sh
node spec/build.mjs
```

The build needs only Node. It reads the front matter, numbers the
chapters from their headings and fills [template.html](template.html).
[style.css](style.css) holds the layout.

Appendix A embeds declarations from the data model. The
`{{modelTypes entity}}` catalogue lists [Core](../datamodel/entities/core/),
[Reported](../datamodel/entities/reported/) and [Control](../datamodel/control/)
entities in shared type number order. It reads one `[key]` field or the
`[singleton]` marker on each root. All `[redact]` annotations currently
occur within these roots, including inline children. If a shared type
gains one, the build will need to resolve references to that type.

The `event`, `control` and `supporting` groups in `modelReference()` supply
the other three lists, including the logical
[authorisation state](../datamodel/materialised/authorisation.dm) under supporting types. Each entry has a stable fragment such as
`#type-ControlWrite`. The build checks that the names included in the
reference are unique. Native disclosures keep the declarations available
offline without JavaScript. JavaScript adds search, filters, direct
navigation and the Bunait viewer.

Appendix B and the operation count use the client and cluster
[declarations](../datamodel/protocols/) and the [control](../datamodel/control/write.dm), link and system
[operation IDs](../datamodel/wire/operation_ids.dm). When adding an
operation, classify it in [operations.mjs](operations.mjs) and describe
its evidence, permitted changes and effects. Use `[]` for a proposal
accepted unchanged and `null` where there is no proposed mutation list.
The build rejects missing or stale entries and duplicate IDs. The
expandable entries work offline. Each exchange includes its message
and transition declaration from the model. Link to an entry with
`[Control submission](#operation-Client.SubmitControl)`. JavaScript adds
search, filters and automatic expansion of linked entries.

For §6 the build counts the members of the `Authz…Permission` enums in
[`authz.dm`](../datamodel/entities/core/authz.dm). The marker
`{{access Client.EntityWrites@28}}` quotes the operation's access laws.
The same syntax accepts an entity declaration, as in `{{access PlainValue@R5}}`.

Appendix C uses [laws.mjs](laws.mjs) to index the formatted declarations
in [model.root](../datamodel/model.root), excluding `storage` and `proposed`.
The index includes laws implied by keys, singletons and enum transitions. It relies
on Bunait's four-space indentation to identify nested declarations. All
law text is available offline, with search and filters when JavaScript
is enabled.

After changing the model or indexer, compare the law identifiers and
permission counts with the Bunait compiler. The check also verifies that
each permission family belongs to exactly one grant scope and that its
tag matches the corresponding wire refusal. This optional check uses
`../bunait-dsl/target/debug/bunait` by default. Set `BUNAIT` to select
another binary.

```sh
node spec/check-laws.mjs
```

The build replaces each `{{figure id}}` with the corresponding figure from
[block-examples.html](block-examples.html),
[authority-example.html](authority-example.html) or
[proof-example.html](proof-example.html). Open any of these to preview
the diagram. Each preview shares its figure stylesheet with the specification.

## Writing conventions

Describe the model and its behaviour in the present tense. When a rule
requires an action, name the participant responsible for it. Use
`must` or `must not` where the obligation needs emphasis. Worked examples
describe the inputs and results without directing the reader.

- `## 7. Writes` and `### 7.3 Authors` set the number shown in the page.
  Anchors come from the title alone, so renumbering keeps links.
- Give each appendix a chapter heading such as `## A. Data model reference`.
  Use `### A.1 Entity catalogue` for sections in the contents and
  `####` for headings within those sections.
- `[§](#access)` renders as "§6 Access" with the current number.
  The build fails on an unknown anchor.
- A paragraph starting `*To be written:*` renders as an open item.

## Bunait snippets

Use `{{bunait plain_value space vault_directory scalars:FileName}}` on
its own line. The first name selects a file in
[`entities/core`](../datamodel/entities/core/), without the `.dm` suffix.
The remaining names supply definitions for inline expansion. A suffix
such as `:FileName` selects a single declaration from a shared file.
The build embeds escaped model text so the page works offline.

In §7.1, `{{write ProposedWrite}}` and `{{write WriteEvent}}` read the
[proposal](../datamodel/protocols/common.dm) and
[event](../datamodel/block/block.dm) declarations. Both views use short
names for types from the block module so the viewer can expand them.

To quote one type, law block or operation, use
`{{bunait-block wire/core_stream type CoreMutation}}`,
`{{bunait-block entities/core/plain_value laws instance}}` or
`{{bunait-block protocols/client/writes operation EntityWrites}}`.
The path is relative to `datamodel`. The named block must occur once
in the file. The build preserves the tags and strips the enclosing
indentation.

The viewer highlights `pre[data-bunait]` excerpts and defers the
contents of closed Appendix C entries until they are opened. Interactive
declarations also support expanding all linked types or following
individual references.

The two files in `spec/vendor` are copies of the read-only viewer from
the sibling Bunait DSL repository. To update them, run the following
from the OpenDeploy repository root.

```sh
cp ../bunait-dsl/editors/web/bunait-view.js ../bunait-dsl/editors/web/bunait-view.css spec/vendor/
node spec/build.mjs
```
