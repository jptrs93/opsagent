# User Documentation

These articles are the authoritative description of OpenDeploy's design
and operator workflows. Mark planned behaviour at the point of use and
give the current Rust limit. Keep engineering details in the
[implementation notes](../docs/README.md) and formal contracts in the
[specification](../datamodel/README.md).

SvelteKit, Svelte 5 and `adapter-static` build a static site.

## Commands

Run these commands in `user-docs/` with Node.js 22.12 or later and pnpm:

```sh
pnpm install
pnpm dev
```

To check and build the site:

```sh
pnpm check
pnpm build
pnpm preview
```

Publish the contents of `build/` to a static host with directory-index support.
The site includes `/`, the guides under `/guides/`, the concepts and design
articles under `/design/` (networking at `/design/networking/`, logging at
`/design/logging/`), the reference pages under `/reference/`, and the
`/data-model/index.html` viewer. The old `/networking.html` and `/logging.html`
URLs redirect to `/design/networking/` and `/design/logging/`. With JavaScript
enabled, these redirects also retain query strings and anchors.

Run checks and builds sequentially: both SvelteKit commands write generated
files under `.svelte-kit/`.

## Editing

- Pages: `src/routes/<group>/<slug>/+page.svelte`, with `<group>` one of `guides`,
  `design` and `reference`; the home page is `src/routes/+page.svelte`.
- Navigation: the groups, pages and section anchors in `src/lib/nav.ts`; the
  layout that renders them is `src/routes/+layout.svelte`.
- Article styles: `src/app.css`.
- Code examples: `networking-snippets.ts`, `logging-snippets.ts`,
  `dsl-snippets.ts`, `getting-started-snippets.ts` and
  `deployment-reference-snippets.ts` in `src/lib/`.
- Diagrams: `NetworkDiagram.svelte`, `NodeDiagram.svelte` and
  `ClusterStateDiagram.svelte` in `src/lib/`. Each also has a page of its own:
  `/design/networking/diagram/`, `/design/networking/node-diagram/` and
  `/design/introduction/diagram/`.
- Log-event definitions: `src/lib/log-event.ts`, with Protobuf, Smithy, and TypeScript tabs.
- Code rendering: `CodeBlock.svelte`, `CodeTabs.svelte`, and `languages.ts` in `src/lib/`.

CodeMirror is loaded in the browser and configured read-only. Prerendered HTML
contains each code example as plain text, so the articles remain readable without
JavaScript or if the editor fails to load. Tabs support keyboard navigation, and
copy buttons copy the selected representation. Clipboard access requires HTTPS
or localhost; on unsupported origins, the source can still be selected manually.

The schema tabs describe the same logical event model, not interchangeable wire
encodings. TypeScript uses `bigint` for 64-bit integers and nanosecond timestamps;
Smithy uses constrained integer shapes for unsigned values and native lists
for arrays; TypeScript uses array types directly. Protobuf retains the wrapper
messages needed for arrays inside maps. HCL and Smithy
highlighting uses display lexers, not validators.

The standalone data-model viewer remains sourced from `data-model/`. Dev and
build commands copy it into the ignored `static/data-model/` directory; edit the
original files rather than that generated copy.

## Browser Tests

Tests require Python 3 for a plain static HTTP server and Playwright's Chromium:

```sh
pnpm exec playwright install chromium
pnpm build
pnpm test
```

The tests serve `build/`, not the SvelteKit development server. Each test runs
in desktop/mobile and light/dark modes. They cover the networking and logging
articles, JavaScript-disabled content, CodeMirror highlighting and read-only
behavior, schema tabs and copying, navigation, legacy redirects, every page in
`src/lib/nav.ts` with its title and section anchors, and the certificate
choice of the getting started guide.
