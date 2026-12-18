import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import { readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { brotliCompressSync, constants, gzipSync } from 'node:zlib'

const COMPRESSED = /\.(html|js|mjs|css|wasm|json|svg|txt)$/

function files(dir) {
    return readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
        const path = join(dir, entry.name)
        return entry.isDirectory() ? files(path) : [path]
    })
}

// The primary serves a `.br` or `.gz` file beside a file of the build to a
// browser that takes the encoding, and holds both in a release.
function precompress() {
    let dir
    return {
        name: 'opendeploy-precompress',
        apply: 'build',
        configResolved(config) {
            dir = join(config.root, config.build.outDir)
        },
        closeBundle() {
            for (const path of files(dir).filter(path => COMPRESSED.test(path))) {
                const plain = readFileSync(path)
                const forms = {
                    br: brotliCompressSync(plain, {
                        params: {
                            [constants.BROTLI_PARAM_QUALITY]: constants.BROTLI_MAX_QUALITY,
                            [constants.BROTLI_PARAM_SIZE_HINT]: plain.length,
                        },
                    }),
                    gz: gzipSync(plain, { level: 9 }),
                }
                for (const [suffix, bytes] of Object.entries(forms)) {
                    if (bytes.length < plain.length) writeFileSync(`${path}.${suffix}`, bytes)
                }
            }
        },
    }
}

// The page names the WASM core, so the browser fetches it beside the script
// that would otherwise ask for it only once it has run.
function preloadCore() {
    return {
        name: 'opendeploy-preload-core',
        apply: 'build',
        transformIndexHtml: {
            order: 'post',
            handler(html, { bundle }) {
                return Object.keys(bundle ?? {})
                    .filter(name => name.endsWith('.wasm'))
                    .map(name => ({
                        tag: 'link',
                        attrs: { rel: 'preload', href: `/${name}`, as: 'fetch', type: 'application/wasm', crossorigin: true },
                        injectTo: 'head',
                    }))
            },
        },
    }
}

// The page shows its loading line before the stylesheet arrives: the
// stylesheet loads beside the script and applies once it is in, and the
// script waits for it before it shows the first page.
function deferStyles() {
    return {
        name: 'opendeploy-defer-styles',
        apply: 'build',
        transformIndexHtml: {
            order: 'post',
            handler(html) {
                return html.replace(/<link rel="stylesheet"([^>]*?) href="([^"]+)">/g,
                    '<link rel="preload" as="style"$1 href="$2">\n    <link rel="stylesheet"$1 href="$2" media="print" onload="this.media=\'all\'">')
            },
        },
    }
}

export default defineConfig({
    plugins: [
        tailwindcss(),
        deferStyles(),
        preloadCore(),
        precompress(),
    ],
    build: {
        outDir: 'dist',
        emptyOutDir: true,
    },
    server: {
        proxy: {
            '/tunnel': { target: 'ws://localhost:8080', ws: true },
            '/transfer': {
                target: 'http://localhost:8080',
                changeOrigin: true,
            },
            '/agent': { target: 'http://localhost:8080' },
            '/agent-instructions.txt': { target: 'http://localhost:8080' },
        }
    }
})
