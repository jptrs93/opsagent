# OpenDeploy Protocol Specification

Edit [spec.md](spec.md), then render [index.html](index.html):

```sh
node spec/build.mjs
```

The build needs only Node. It reads the front matter, numbers the
chapters from their headings and fills [template.html](template.html).
[style.css](style.css) holds the layout.

For §2.1 the build counts entity types (`@R`) in the [core](../datamodel/entities/core/)
and [reported](../datamodel/entities/reported/) modules. It counts client and
cluster [operations](../datamodel/protocols/) plus the system operations in
the [registry](../datamodel/wire/operation_ids.dm).

The build replaces each `{{figure id}}` with the corresponding figure from
[block-examples.html](block-examples.html) or
[authority-example.html](authority-example.html). Open either file to preview
the diagram. The previews and specification share [block-figure.css](block-figure.css)
and [authority-figure.css](authority-figure.css).

## Writing conventions

- `## 7. Writes` and `### 7.3 Proposals` set the number shown in the page.
  Anchors come from the title alone, so renumbering keeps links.
- `[§](#access)` renders as "§6 Access" with the current number.
  The build fails on an unknown anchor.
- A paragraph starting `*To be written:*` renders as an open item.
