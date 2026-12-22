import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
export default defineConfig({ plugins: [react(), tailwindcss()], clearScreen: false, server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    // The help page imports the repository README (`../README.md?raw`), which
    // lives one level above this project.
    fs: { allow: ['..'] },
    watch: { ignored: ['**/src-tauri/**'] },
  }, envPrefix: ['VITE_', 'TAURI_ENV_'], build: { target: process.env.TAURI_ENV_PLATFORM === 'windows' ? 'chrome105' : 'safari13' }, test: { testTimeout: 20000 } })
