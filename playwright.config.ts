import { defineConfig } from '@playwright/test'
export default defineConfig({
  testDir: './tests-ui',
  workers: 2,
  timeout: 30000,
  reporter: 'line',
  outputDir: 'artifacts/playwright',
  use: {
    baseURL: 'http://127.0.0.1:1429',
    viewport: { width: 1280, height: 820 },
    locale: 'zh-CN',
    timezoneId: 'Asia/Shanghai',
    screenshot: 'only-on-failure',
  },
  webServer: {
    command: 'pnpm exec vite preview --host 127.0.0.1 --port 1429 --strictPort',
    url: 'http://127.0.0.1:1429',
    reuseExistingServer: false,
    timeout: 45000,
  },
})
