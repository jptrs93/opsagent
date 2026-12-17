# OpenDeploy Protocol Specification

Edit [spec.md](spec.md), then render [index.html](index.html):

```sh
node spec/build.mjs
```

The build needs only Node. It reads the front matter, numbers the
chapters from their headings and fills [template.html](template.html).
[style.css](style.css) holds the layout.

## Writing conventions

- `## 7. Writes` and `### 7.3 Proposals` set the number shown in the page.
  Anchors come from the title alone, so renumbering keeps links.
- `[§](#access)` renders as "§6 Access" with the current number.
  The build fails on an unknown anchor.
- A paragraph starting `*To be written:*` renders as an open item.
