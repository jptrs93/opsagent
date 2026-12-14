import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
    plugins: [
        tailwindcss(),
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
            }
        }
    }
})
