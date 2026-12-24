import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  server: { host: '127.0.0.1', port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**', '**/.cache/**'] } },
  clearScreen: false,
  build: {
    outDir: 'dist/web', emptyOutDir: false, target: 'es2022',
    rollupOptions: { output: { manualChunks(id) {
      if (id.includes('/zrender/')) return 'renderer'
      if (id.includes('/echarts/')) return 'charts'
    } } },
  },
})
