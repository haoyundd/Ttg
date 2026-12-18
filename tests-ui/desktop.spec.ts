import { test, expect, type Page } from '@playwright/test'
import type { Settings, Query } from '../ui/models'

// 测试数据只注入 Playwright 页面的 IPC 边界，不参与生产构建，也不访问真实历史。
async function open(
  page: Page,
  mode:
    | 'fresh'
    | 'history'
    | 'offline'
    | 'empty'
    | 'unknownDisplay'
    | 'unknownInput'
    | 'restricted' = 'history',
) {
  await page.addInitScript((mode) => {
    const empty = mode === 'empty' || mode === 'fresh'
    const start = Date.parse('2026-12-18T00:00:00+08:00') / 1000
    const names = [
      'Chrome',
      'Visual Studio Code',
      '微信',
      'Steam',
      '哔哩哔哩',
      '文件资源管理器',
      '很长的应用名称仅用于验证表格和窗口在特殊场景下的自适应能力',
    ]
    const keys = ['chrome', 'code', 'wechat', 'steam', 'bilibili', 'explorer', 'long_process_name']
    const MiB = 1024 ** 2
    const entries = keys.map((key, i) => [
      key,
      {
        label: names[i],
        category: ['浏览', '学习', '社交', '游戏', '娱乐', '系统', '工具'][i],
        hidden: false,
        proxy: false,
        dailyMib: 0,
        monthlyMib: 0,
      },
    ])
    const config = {
      version: '0.2.0',
      canImport: mode === 'fresh',
      autostart: mode !== 'restricted',
      startupUnavailable: mode === 'restricted',
      startupBlocked: false,
      prefs: {
        started: mode !== 'fresh',
        paused: mode === 'fresh',
        closeToTray: true,
        dayStart: 0,
        idleMinutes: 5,
        dailyMinutes: 0,
        dailyMib: 10240,
        monthlyMib: 0,
        network: true,
        rules: Object.fromEntries(entries),
      } as Settings,
    }
    const channels = (n: number) => ({
      direct: { rx: Math.floor(n * 0.84), tx: n - Math.floor(n * 0.84) },
      proxy: { rx: Math.floor(n * 0.54), tx: 12 },
    })
    const row = (screen: number, n: number) => ({
      screen,
      active: Math.floor(screen * 0.75),
      idle: Math.ceil(screen * 0.25),
      unknown: 0,
      net: {
        observed: empty ? 0 : 3600,
        device: empty ? 0 : 3600,
        perapp: empty || mode === 'offline' ? 0 : 3600,
        lost: 0,
        bytes: { rx: Math.floor(n * 0.9), tx: n - Math.floor(n * 0.9) },
      },
      traffic: mode === 'offline' ? channels(0) : channels(n),
      contexts: [channels(n * 0.5), channels(n * 0.3), channels(n * 0.15), channels(n * 0.05)],
    })
    const fractions = [
      0, 0, 0, 0, 0, 0, 0, 0.15, 0.43, 0.72, 0.52, 0.93, 0.28, 0.13, 0.78, 0.56, 0.64, 0.86, 0.43, 0.12,
      0, 0, 0, 0,
    ]
    const slots = fractions.map((v, i) => ({
      ...row(empty ? 0 : Math.floor(v * 3600), empty ? 0 : Math.floor(v * 1152 * MiB)),
      at: start + i * 3600,
    }))
    const apps = empty
      ? {}
      : Object.fromEntries(
          keys.map((key, i) => [
            key,
            row(
              [9160, 6310, 3860, 1910, 1180, 650, 450][i],
              [2737, 180, 533, 3876, 891, 65, 12][i] * MiB,
            ),
          ]),
        )
    const rates = Array.from({ length: 60 }, (_, i) => ({
      at: start + 70000 + i,
      bytes: {
        rx: Math.floor(
          (i % 13 === 3 ? 20 : 1.2 + Math.abs(Math.sin(i * 0.85) * 6 + Math.sin(i * 0.5) * 4)) * MiB,
        ),
        tx: Math.floor((i % 17 === 0 ? 6 : Math.abs(Math.sin(i * 0.35) * 2)) * MiB),
      },
    }))
    const timeline = empty
      ? []
      : Array.from({ length: 16 }, (_, i) => ({
          app: keys[i % 6],
          state: i % 3 === 0 ? 'idle' : 'active',
          start: start + 31000 + i * 150,
          end: start + 31150 + i * 150,
        }))
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      value: {
        metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
        async invoke(
          command: string,
          args: { query: Query; prefs: Settings; autostart: boolean | null },
        ) {
          if (command === 'config') return JSON.parse(JSON.stringify(config))
          if (command === 'live')
            return {
              today: '2026-12-18',
              now: start + 70100,
              started: config.prefs.started,
              recording: config.prefs.started && !config.prefs.paused,
              display: 'active',
              proxy: true,
              network: config.prefs.paused ? 'paused' : mode === 'offline' ? 'offline' : 'live',
              networkError:
                mode === 'offline'
                  ? '未安装 TtgNetwork。请重新运行安装包，保留默认目录并启用分应用网络统计。'
                  : null,
              error: null,
              apps: empty ? {} : { chrome: channels(8 * MiB) },
              rates: empty || config.prefs.paused ? [] : rates,
            }
          if (command === 'report')
            return {
              report: {
                first: args.query.first,
                last: args.query.last,
                total: empty
                  ? row(0, 0)
                  : mode === 'unknownDisplay'
                    ? { ...row(0, 8832 * MiB), unknown: 3600 }
                    : mode === 'unknownInput'
                      ? { ...row(300, 8832 * MiB), active: 0, idle: 0 }
                      : row(23520, 8832 * MiB),
                slots,
                apps,
                timeline,
              },
              icons: {},
              previous: row(15890, 6700 * MiB),
              budgets: empty
                ? []
                : [
                    {
                      app: '',
                      channel: 'device',
                      period: '2026-12-18',
                      used: 8832 * MiB,
                      limit: 10240 * MiB,
                      available: true,
                    },
                  ],
            }
          if (command === 'configure') {
            if (mode === 'restricted' && args.autostart !== null) throw new Error('不应修改启动项')
            config.prefs = JSON.parse(JSON.stringify(args.prefs))
            if (args.autostart !== null) config.autostart = args.autostart
            return
          }
          if (command === 'toggle') {
            config.prefs.paused = !config.prefs.paused
            return
          }
          if (command === 'adopt_legacy') {
            config.canImport = false
            return
          }
          if (command === 'save_file' || command === 'clear_history') return true
          if (command === 'retry') return
          throw new Error('未预期的命令 ' + command)
        },
      },
    })
  }, mode)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: '使用概览' })).toBeVisible()
  await expect(page.locator('.metric').first()).toBeVisible()
  await expect(page.locator('.chart svg').first()).toBeVisible()
}
const pages = ['概览', '应用', '流量', '时间轴', '报告', '设置']
const titles = ['使用概览', '应用统计', '网络流量', '时间轴', '使用报告', '设置']
async function go(page: Page, i: number) {
  await page.locator('nav').getByRole('button', { name: pages[i], exact: true }).click()
  await expect(page.locator('h1')).toHaveText(titles[i])
}
test('六页可用，宽度不溢出', async ({ page }) => {
  const failures: string[] = []
  page.on('pageerror', (e) => failures.push(e.message))
  await open(page)
  for (const [i] of pages.entries()) {
    await go(page, i)
    if (i === 3) await expect(page.locator('.session').first()).toBeVisible()
    await page.screenshot({ path: 'artifacts/preview/page-' + i + '.png' })
    expect(await page.locator('main').evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(
      1,
    )
  }
  expect(failures).toEqual([])
})
test('首次预览不写设置、可返回引导且保留导入机会和勾选状态', async ({ page }) => {
  await open(page, 'fresh')
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('checkbox').first().uncheck()
  await dialog.getByText('先看看').click()
  await expect(dialog).not.toBeVisible()
  await expect(page.getByText('尚未开始', { exact: true })).toBeVisible()
  await go(page, 5)
  await expect(page.locator('.preferences')).toHaveAttribute('inert', '')
  await page.getByRole('button', { name: '首次设置' }).click()
  await expect(dialog.getByRole('checkbox').first()).not.toBeChecked()
  await expect(dialog.getByText('导入旧记录')).toBeVisible()
  await dialog.getByText('开始记录').click()
  await expect(dialog).not.toBeVisible()
  await expect(page.locator('.preferences input[type="checkbox"]').first()).not.toBeChecked()
})
test('首次选择可导入并取消登录启动', async ({ page }) => {
  await open(page, 'fresh')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toBeVisible()
  await page.screenshot({ path: 'artifacts/preview/welcome.png' })
  await dialog.getByText('导入旧记录').click()
  await expect(dialog.getByText('历史记录与设置已校验并导入。')).toBeVisible()
  await dialog.getByRole('checkbox').first().uncheck()
  await dialog.getByText('开始记录').click()
  await expect(dialog).not.toBeVisible()
  await go(page, 5)
  await expect(page.getByRole('checkbox').first()).not.toBeChecked()
})
test('搜索、应用详情、别名和额度', async ({ page }) => {
  await open(page)
  await page.keyboard.press('Control+k')
  const search = page.locator('#app-search')
  await expect(search).toBeFocused()
  await search.fill('wechat')
  await expect(page.locator('tbody tr')).toHaveCount(1)
  await page.locator('tbody tr').first().click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toBeVisible()
  await dialog.getByLabel('显示别名').fill('聊天')
  await dialog.getByLabel('每日额度').fill('800')
  await dialog.getByLabel('计量依据').selectOption({ label: '本机代理' })
  await page.screenshot({ path: 'artifacts/preview/detail.png' })
  await dialog.getByText('保存规则').click()
  await expect(dialog).not.toBeVisible()
  await expect(page.locator('tbody tr').first()).toContainText('聊天')
})
test('暂停、继续、切换日期、报告与导出', async ({ page }) => {
  await open(page)
  await page.getByRole('button', { name: '暂停记录' }).click()
  await expect(page.getByText('已暂停').first()).toBeVisible()
  await page.getByRole('button', { name: '继续记录' }).click()
  await page.getByRole('button', { name: '选择日期' }).click()
  await page.getByText('近 7 天').click()
  await go(page, 4)
  await expect(page.getByText('近七天周报')).toBeVisible()
  await page.getByRole('button', { name: '导出 CSV' }).click()
  await expect(page.getByRole('status')).toHaveText('CSV 已导出')
})
test('服务未连接仍显示整机用量', async ({ page }) => {
  await open(page, 'offline')
  await go(page, 2)
  await expect(page.getByText('重新连接')).toBeVisible()
  await expect(page.getByText(/分应用覆盖 0%/)).toBeVisible()
  await expect(page.getByText(/未安装 TtgNetwork/)).toBeVisible()
  await expect(page.getByText('8.63 GiB', { exact: true }).first()).toBeVisible()
  await page.screenshot({ path: 'artifacts/preview/offline.png' })
})
test('空数据状态不伪造测量值', async ({ page }) => {
  await open(page, 'empty')
  await expect(page.locator('.metric.traffic .digits')).toHaveText('—')
  await page.screenshot({ path: 'artifacts/preview/empty.png' })
})
for (const scale of [1, 1.25, 1.5, 2]) {
  test('缩放 ' + scale, async ({ browser }) => {
    const ctx = await browser.newContext({
      viewport: { width: Math.floor(1600 / scale), height: Math.floor(1000 / scale) },
      deviceScaleFactor: scale,
      timezoneId: 'Asia/Shanghai',
    })
    const page = await ctx.newPage()
    await open(page)
    for (const [i] of pages.entries()) {
      await go(page, i)
      expect(
        await page.locator('main').evaluate((e) => e.scrollWidth - e.clientWidth),
      ).toBeLessThanOrEqual(1)
      if (!i) await page.screenshot({ path: 'artifacts/preview/scale-' + scale + '.png' })
    }
    await ctx.close()
  })
}

test('屏幕状态未知不展示成零时长，网络仍可查看', async ({ page }) => {
  await open(page, 'unknownDisplay')
  await expect(page.locator('.metric.screen .digits')).toHaveText('—')
  await expect(page.locator('.metric.active .digits')).toHaveText('—')
  await expect(page.getByText(/屏幕状态缺测/)).toBeVisible()
  await expect(page.locator('.metric.traffic .digits')).toContainText('8.63')
  await go(page, 4)
  await expect(page.locator('.comparison strong').first()).toHaveText('—')
})
test('只有输入状态未知时保留亮屏时长', async ({ page }) => {
  await open(page, 'unknownInput')
  await expect(page.locator('.metric.screen .digits')).toContainText('5分')
  await expect(page.locator('.metric.active .digits')).toHaveText('—')
  await expect(page.getByText(/输入状态缺测/)).toBeVisible()
})
test('隐藏应用需要明确二次确认，取消不提交规则', async ({ page }) => {
  await open(page)
  await go(page, 1)
  const detail = page.getByRole('dialog')
  await page.locator('tbody tr').first().click({ button: 'right' })
  await page.getByText('详情与应用规则').click()
  await detail.getByRole('checkbox').check()
  await detail.getByText('保存规则').click()
  await expect(detail.getByText('确认匿名化')).toBeVisible()
  await detail.getByRole('button', { name: '取消', exact: true }).click()
  await page.locator('tbody tr').first().click()
  await expect(detail.getByRole('checkbox')).not.toBeChecked()
  await detail.getByRole('checkbox').check()
  await detail.getByText('保存规则').click()
  await detail.getByText('确认匿名化').click()
  await expect(detail).not.toBeVisible()
  await go(page, 5)
  await expect(page.getByText(/已隐藏/)).toBeVisible()
})
test('自定义时间拒绝倒序和超长范围，接受有效日期', async ({ page }) => {
  await open(page)
  await page.getByRole('button', { name: '选择日期' }).click()
  const start = page.getByLabel('开始日期')
  const end = page.getByLabel('结束日期')
  await start.fill('2026-12-17')
  await end.fill('2026-12-01')
  await page.getByText('应用日期范围').click()
  await expect(page.getByRole('status')).toContainText('366')
  await start.fill('2025-11-01')
  await page.getByText('应用日期范围').click()
  await expect(start).toBeVisible()
  await start.fill('2026-11-27')
  await page.getByText('应用日期范围').click()
  await expect(start).not.toBeVisible()
  await go(page, 4)
  await expect(page.getByText('自定义报告')).toBeVisible()
  await expect(page.getByText('2026.11.27 — 2026.12.01')).toBeVisible()
})
test('网络与本机代理可分开查看，应用可按上传和实时网速排序', async ({ page }) => {
  await open(page)
  await go(page, 2)
  const order = page.getByLabel('排序方式')
  await order.selectOption('tx')
  await expect(page.locator('tbody tr').first()).toContainText('Steam')
  await order.selectOption('rate')
  await expect(page.locator('tbody tr').first()).toContainText('Chrome')
  await page.getByRole('button', { name: '本机代理', exact: true }).click()
  await expect(page.getByText(/仅统计应用与系统显式本机代理/)).toBeVisible()
  await expect(page.locator('tbody tr').first()).toContainText('1.44 GiB')
})

test('系统策略限制自启时仍可独立保存其他设置', async ({ page }) => {
  await open(page, 'restricted')
  await go(page, 5)
  await expect(page.getByText(/系统限制读取启动项/)).toBeVisible()
  await expect(page.getByRole('checkbox').first()).toBeDisabled()
  await page.getByLabel(/空闲判定/).fill('14')
  await page.getByRole('button', { name: '保存设置' }).click()
  await expect(page.getByRole('status')).toHaveText('设置已保存')
  await go(page, 0)
  await go(page, 5)
  await expect(page.getByLabel(/空闲判定/)).toHaveValue('14')
})
test('从设置关闭自启后暂停记录，重新查看仍为关闭', async ({ page }) => {
  await open(page)
  await go(page, 5)
  await page.getByRole('checkbox').first().uncheck()
  await page.getByRole('button', { name: '保存设置' }).click()
  await expect(page.getByRole('status')).toHaveText('设置已保存')
  await go(page, 0)
  await page.getByRole('button', { name: '暂停记录' }).click()
  await go(page, 5)
  await expect(page.getByRole('checkbox').first()).not.toBeChecked()
  await expect(page.getByRole('button', { name: '清空', exact: true })).toBeEnabled()
})
