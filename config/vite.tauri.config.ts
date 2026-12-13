import { markdownParserAliases } from './build-plugins/markdown-parser-exports'
import { resolve } from 'node:path'
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { createPdfjsViewerAssetsPlugin } from './build-plugins/pdfjs-viewer-assets'
import { createViteCacheRetentionPlugin } from './build-plugins/vite-cache-retention'
import {
  ignoreIneffectiveDynamicImport,
  RENDERER_CHUNK_SIZE_WARNING_LIMIT_KB
} from './build-plugins/rollup-warning-filter'
import { reactPluginOptions } from './build-plugins/react-compiler'
import { resolveBuildSourceCommit } from './scripts/build-identity/build-source-commit.mjs'

const repoRoot = resolve(import.meta.dirname, '..')

export default defineConfig({
  root: resolve(repoRoot, 'src/renderer'),
  cacheDir: resolve(repoRoot, '.cache/vite/tauri'),
  base: './',
  server: {
    host: '127.0.0.1',
    port: Number(process.env.ORCA_TAURI_DEV_PORT) || 5291,
    strictPort: true
  },
  plugins: [
    react(reactPluginOptions()),
    tailwindcss(),
    createPdfjsViewerAssetsPlugin(),
    createViteCacheRetentionPlugin()
  ],
  define: {
    ORCA_FEATURE_WALL_ENABLED: 'true',
    ORCA_BUILD_COMMIT: JSON.stringify(resolveBuildSourceCommit())
  },
  resolve: {
    alias: {
      ...markdownParserAliases,
      '@xterm/addon-ligatures': resolve(
        repoRoot,
        'node_modules/@xterm/addon-ligatures/lib/addon-ligatures.js'
      ),
      '@renderer': resolve(repoRoot, 'src/renderer/src'),
      '@': resolve(repoRoot, 'src/renderer/src')
    }
  },
  build: {
    outDir: resolve(repoRoot, 'out/tauri'),
    emptyOutDir: true,
    reportCompressedSize: false,
    chunkSizeWarningLimit: RENDERER_CHUNK_SIZE_WARNING_LIMIT_KB,
    rollupOptions: {
      input: {
        main: resolve(repoRoot, 'src/renderer/index.html'),
        popout: resolve(repoRoot, 'src/renderer/popout.html'),
        space: resolve(repoRoot, 'src/renderer/space.html'),
        'bridge-smoke': resolve(repoRoot, 'src/renderer/tauri-smoke.html')
      },
      onwarn: ignoreIneffectiveDynamicImport
    }
  },
  worker: {
    format: 'es'
  }
})
