import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: { watch: { ignored: ['**/src-tauri/**', '**/artifacts/**', '**/target/**'] } },
  build: {
    // Vite 按实际进入产物的模块生成清单，打包时再加上组件单独提供的 NOTICE。
    license: { fileName: '.vite/licenses.json' },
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
