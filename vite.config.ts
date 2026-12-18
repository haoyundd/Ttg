import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: { watch: { ignored: ['**/src-tauri/**', '**/artifacts/**', '**/target/**'] } },
  build: {
    target: 'es2022',
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/echarts/') || id.includes('/zrender/')) return 'charts'
        },
      },
    },
    chunkSizeWarningLimit: 600,
  },
})
