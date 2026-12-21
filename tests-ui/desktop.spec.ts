import { test, expect, type Page } from '@playwright/test'
import manifest from '../package.json' with { type: 'json' }
import type { Settings, Query, WebSettings, WebStat } from '../ui/models'

const { version } = manifest

// 测试数据只注入 Playwright 页面的 IPC 边界，不参与生产构建，也不访问真实历史。
async function open(
  page: Page,
  mode:
    | 'fresh'
    | 'upgraded'
    | 'newRelease'
    | 'versionOnly'
    | 'updateError'
    | 'history'
    | 'webHistory'
    | 'webNight'
    | 'webDuplicates'
    | 'offline'
    | 'networkQuality'
    | 'empty'
    | 'unknownDisplay'
    | 'unknownInput'
    | 'restricted' = 'history',
) {
  const sample = [mode, version]
  await page.addInitScript((fixture) => {
    const [mode, version] = fixture
    const webSample = mode === 'webHistory' || mode === 'webDuplicates' || mode === 'webNight'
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
      version,
      hasUpgradeBackup: mode === 'history',
      canImport: mode === 'fresh',
      autostart: mode !== 'restricted',
      startupUnavailable: mode === 'restricted',
      startupBlocked: false,
      prefs: {
        started: mode !== 'fresh',
        paused: mode === 'fresh' || mode === 'upgraded',
        autoUpdates:
          mode === 'fresh' || mode === 'upgraded'
            ? null
            : mode === 'newRelease' || mode === 'versionOnly' || mode === 'updateError',
        closeToTray: true,
        dayStart: 0,
        idleMinutes: 5,
        dailyMinutes: 0,
        dailyMib: 10240,
        monthlyMib: 0,
        network: true,
        web: { mode: webSample ? 'pages' : 'off', domains: [], onlyListed: false, activeOnly: false },
        rules: Object.fromEntries(entries),
      } as Settings,
    }
    const channels = (n: number) => ({
      direct: { rx: Math.floor(n * 0.84), tx: n - Math.floor(n * 0.84) },
      proxy: { rx: Math.floor(n * 0.54), tx: n > 0 ? 12 : 0 },
    })
    const row = (screen: number, n: number) => ({
      screen,
      active: Math.floor(screen * 0.75),
      idle: Math.ceil(screen * 0.25),
      unknown: 0,
      net: {
        observed: empty ? 0 : 3600,
        device: empty ? 0 : mode === 'networkQuality' ? 3599 : 3600,
        perapp: empty || mode === 'offline' ? 0 : mode === 'networkQuality' ? 3598 : 3600,
        lost: mode === 'networkQuality' ? 4 : 0,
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
    // 模拟某段流量在直连通道无法确认进程，代理通道全部可归属。
    if (mode === 'networkQuality') {
      const unknown = row(0, 2208 * MiB)
      unknown.traffic.proxy = { rx: 0, tx: 0 }
      Object.assign(apps, { ':unknown': unknown })
    }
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
    // 可复核的虚构数据只存在于浏览器测试上下文，两个浏览器共享一个页面。
    let records: WebStat[] = webSample
      ? [
          ['learn.example.com', '线性代数 · 特征向量与特征值', '1', 'chrome', 2015, 1420, 3, 69001],
          ['learn.example.com', '线性代数 · 特征向量与特征值', '1', 'msedge', 185, 80, 1, 69305],
          ['learn.example.com', '概率论 · 条件概率', '2', 'chrome', 1130, 794, 2, 67105],
          ['learn.example.com', '', '', 'chrome', 225, 120, 1, 64555],
          ['video.example.com', '周末旅行 · 走进山间', '3', 'chrome', 2390, 748, 7, 63105],
          ['docs.example.org', '毕业论文写作课 · 访谈提纲', '4', 'chrome', 1450, 1345, 4, 59633],
          ['news.example.com', '本周阅读选编', '5', 'msedge', 763, 623, 6, 48874],
          ['mail.example.org', '收件箱', '6', 'chrome', 324, 253, 5, 42667],
          ['example.net', '', '7', 'chrome', 142, 0, 1, 41700],
        ].map(([host, title, id, browser, screen, active, segments, at]) => ({
          host: String(host),
          title: String(title),
          pageId: String(id).repeat(32),
          browser: browser as WebStat['browser'],
          screen: Number(screen),
          active: Number(active),
          idle: Number(screen) - Number(active),
          segments: Number(segments),
          lastSeen: start + Number(at),
        }))
      : []
    if (mode === 'webDuplicates') {
      records[2].title = records[0].title
      records[5].title = '很长的标题'.repeat(30)
    }
    if (mode === 'webNight') {
      // 长时间放着视频页未操作，另有一条只有前台时间、输入状态完全未知的记录。
      Object.assign(records[4], { screen: 32400, active: 0, idle: 32400 })
      records[8].idle = 0
    }
    // 用浏览器内存模拟服务状态，不在界面验收中启动服务或产生 UAC 提示。
    const status = () =>
      document.documentElement.dataset.serviceStatus ?? (mode === 'offline' ? 'missing' : 'running')
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      value: {
        metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
        async invoke(
          command: string,
          args: {
            query: Query
            first: string
            last: string
            prefs: Settings
            autostart: boolean | null
            autoUpdates: boolean | null
            enabled: boolean
            version: string
            web: WebSettings
            host: string | null
          },
        ) {
          if (command === 'config') return JSON.parse(JSON.stringify(config))
          const state = document.documentElement.dataset
          if (command === 'choose_updates') {
            if (state.failSave === 'yes') throw new Error('模拟保存失败')
            state.choice = String(args.enabled)
            config.prefs.autoUpdates = args.enabled
            return
          }
          if (command === 'acknowledge_update' || command === 'open_version') {
            if (Object.keys(args).join() !== 'version' || args.version !== '0.3.10')
              throw new Error('只能指定提醒版本')
            if (command === 'open_version') state.openVersion = args.version
            else state.updateSeen = String(Number(state.updateSeen ?? 0) + 1)
            return
          }
          if (command === 'network_service_status') return status()
          if (command === 'repair_network_service') {
            if (Object.keys(args ?? {}).length) throw new Error('不允许传入安装路径或命令')
            const state = document.documentElement.dataset
            state.serviceRequests = String(Number(state.serviceRequests ?? 0) + 1)
            if (state.cancelSetup === 'yes') throw '已取消管理员确认，未更改网络服务。'
            state.serviceStatus = 'running'
            return
          }
          if (command === 'live') {
            state.liveReads = String(Number(state.liveReads ?? 0) + 1)
            return {
              updates: {
                attempted: config.prefs.autoUpdates ? start + 64000 : null,
                succeeded: mode !== 'updateError',
                unavailable: false,
                checking: false,
                pending:
                  (mode === 'newRelease' || mode === 'versionOnly') && !state.updateSeen
                    ? {
                        version: '0.3.10',
                        notes:
                          mode === 'versionOnly'
                            ? ''
                            : '更新说明\n<img src=x onerror="alert(1)">\n[点击](https://example.org)',
                      }
                    : null,
              },
              today: '2026-12-18',
              now: start + 70100,
              started: config.prefs.started,
              recording: config.prefs.started && !config.prefs.paused,
              display: 'active',
              webStatus:
                config.prefs.web.mode === 'off'
                  ? 'off'
                  : config.prefs.paused
                    ? 'paused'
                    : records.length
                      ? 'observed'
                      : 'waiting',
              lastWeb: records.length ? start + 69305 : null,
              proxy: true,
              network: !config.prefs.network
                ? 'disabled'
                : config.prefs.paused
                  ? 'paused'
                  : status() !== 'running'
                    ? 'offline'
                    : 'live',
              networkError:
                status() === 'missing'
                  ? '未安装 TtgNetwork。请在设置中安装网络服务，无需移动主程序。'
                  : null,
              error: null,
              apps:
                empty || mode === 'offline' || mode === 'networkQuality'
                  ? {}
                  : { chrome: channels(8 * MiB) },
              appRateSeconds: mode === 'networkQuality' ? 0 : 3,
              rates: empty || config.prefs.paused ? [] : rates,
            }
          }
          if (command === 'web_report') {
            state.webReads = String(Number(state.webReads ?? 0) + 1)
            if (Object.keys(args).sort().join() !== 'first,last') throw new Error('网站查询只接受日期')
            const web = records.filter(
              (r) =>
                args.first <= '2026-12-18' &&
                args.last >= '2026-12-18' &&
                !config.prefs.rules[r.browser]?.hidden,
            )
            if (state.delayWeb === 'yes') {
              await new Promise<void>((resolve) =>
                document.addEventListener('finish-web', () => resolve(), { once: true }),
              )
              state.webReturned = 'yes'
            }
            return { hasWeb: records.length > 0, web }
          }
          if (command === 'report') {
            state.reads = String(Number(state.reads ?? 0) + 1)
            if ('web' in args.query) throw new Error('普通报表不能查询网站数据')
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
          }
          if (command === 'configure_web') {
            if (!config.prefs.started) throw new Error('请先完成首次设置')
            if (args.web.domains.some((v) => v.includes('/'))) throw new Error('请输入有效域名')
            config.prefs.web = JSON.parse(JSON.stringify(args.web))
            return
          }
          if (command === 'clear_web') {
            records = records.filter((r) => args.host && r.host !== args.host)
            return true
          }
          if (command === 'configure') {
            if (mode === 'restricted' && args.autostart !== null) throw new Error('不应修改启动项')
            if (state.failSave === 'yes') throw new Error('模拟保存失败')
            const choice = args.autoUpdates ?? config.prefs.autoUpdates
            config.prefs = JSON.parse(JSON.stringify(args.prefs))
            config.prefs.autoUpdates = choice
            state.submitted = String(args.autoUpdates)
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
          if (command === 'open_releases' || command === 'open_upgrade_backups') {
            if (Object.keys(args ?? {}).length) throw new Error('不可由前端指定路径')
            document.documentElement.dataset.openTarget = command
            return
          }
          if (command === 'save_file' || command === 'clear_history') return true
          if (command === 'retry') return
          throw new Error('未预期的命令 ' + command)
        },
      },
    })
  }, sample)
  await page.goto('/')
  await expect(page.getByRole('heading', { name: '使用概览' })).toBeVisible()
  await expect(page.locator('.metric').first()).toBeVisible()
  await expect(page.locator('.chart svg').first()).toBeVisible()
}
const pages = ['概览', '应用', '流量', '时间轴', '报告', '设置', '网站']
test('新装联网默认关闭，预览和保存失败不授权，手动入口可用', async ({ page }) => {
  await open(page, 'fresh')
  const dialog = page.getByRole('dialog')
  const root = page.locator('html')
  const choice = dialog.getByRole('checkbox', { name: /自动检查新版/ })
  await expect(choice).not.toBeChecked()
  await dialog.getByText('查看新版').click()
  await expect(root).toHaveAttribute('data-open-target', 'open_releases')
  await choice.check()
  await dialog.getByText('先看看').click()
  await expect(root).not.toHaveAttribute('data-submitted')
  await page.getByRole('button', { name: '首次设置' }).click()
  await expect(choice).toBeChecked()
  await root.evaluate((el) => el.setAttribute('data-fail-save', 'yes'))
  await dialog.getByText('开始记录').click()
  await expect(dialog).toContainText('模拟保存失败')
  await expect(root).not.toHaveAttribute('data-submitted')
  await root.evaluate((el) => el.removeAttribute('data-fail-save'))
  await dialog.getByText('开始记录').click()
  await expect(dialog).not.toBeVisible()
  await expect(root).toHaveAttribute('data-submitted', 'true')
})

test('旧版首次选择不改变暂停，拒绝后可在设置单独开启和关闭', async ({ page }) => {
  await open(page, 'upgraded')
  const dialog = page.getByRole('dialog')
  const root = page.locator('html')
  await expect(dialog).toContainText('每 24 小时')
  await page.screenshot({ path: 'artifacts/preview/update-choice.png' })
  await dialog.getByText('暂不开启').click()
  await expect(root).toHaveAttribute('data-choice', 'false')
  await expect(dialog).not.toBeVisible()
  await expect(page.locator('.state')).toContainText('已暂停')
  await go(page, 5)
  const choice = page.getByRole('checkbox', { name: /自动检查新版/ })
  const submit = page.getByRole('button', { name: '保存设置' })
  await expect(choice).not.toBeChecked()
  await choice.check()
  await submit.click()
  await expect(root).toHaveAttribute('data-submitted', 'true')
  await submit.click()
  await expect(root).toHaveAttribute('data-submitted', 'null')
  await choice.uncheck()
  await submit.click()
  await expect(root).toHaveAttribute('data-submitted', 'false')
  await expect(page.locator('.state')).toContainText('已暂停')
})

test('最小化期间不确认已读，恢复后纯文本展示一次，只提交版本号', async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true })
  })
  await open(page, 'newRelease')
  const root = page.locator('html')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(root).not.toHaveAttribute('data-update-seen')
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: false })
    document.dispatchEvent(new Event('visibilitychange'))
  })
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('v0.3.10')
  await expect(dialog).toContainText('<img src=x')
  await expect(dialog.locator('.release-notes img, .release-notes a')).toHaveCount(0)
  await expect(root).toHaveAttribute('data-update-seen', '1')
  await dialog.getByText('前往发布页').click()
  await expect(root).toHaveAttribute('data-open-version', '0.3.10')
  await go(page, 2)
  await expect(dialog).toHaveCount(0)
  await expect(root).toHaveAttribute('data-update-seen', '1')
})

test('接口限流时仅提醒已核实的版本号，用户点击后才前往发布页', async ({ page }) => {
  await open(page, 'versionOnly')
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('v0.3.10')
  await expect(dialog).toContainText('请在 GitHub 查看这个版本的更新说明')
  const root = page.locator('html')
  await expect(root).not.toHaveAttribute('data-open-version')
  await dialog.getByText('前往发布页').click()
  await expect(root).toHaveAttribute('data-open-version', '0.3.10')
})

test('检查失败仅在设置显示，手动发布页仍可打开', async ({ page }) => {
  await open(page, 'updateError')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await go(page, 5)
  await expect(page.getByText(/上次检查未完成/)).toBeVisible()
  await page.getByRole('button', { name: '查看新版' }).click()
  await expect(page.locator('html')).toHaveAttribute('data-open-target', 'open_releases')
})
const titles = ['使用概览', '应用统计', '网络流量', '时间轴', '使用报告', '设置', '网站统计']
async function go(page: Page, i: number) {
  await page.locator('nav').getByRole('button', { name: pages[i], exact: true }).click()
  await expect(page.locator('h1')).toHaveText(titles[i])
}
test('检查新版和查看备份只响应点击，不改动正在编辑的偏好', async ({ page }) => {
  await open(page)
  await go(page, 5)
  await expect(page.locator('.save-bar')).toContainText('Ttg v' + version)
  await expect(page.getByRole('button', { name: '查看新版' })).toBeInViewport()
  await expect(page.locator('html')).not.toHaveAttribute('data-open-target')
  const idle = page.getByRole('spinbutton', { name: /空闲判定/ })
  await idle.fill('23')
  await page.getByRole('button', { name: '查看新版' }).click()
  await expect(page.locator('html')).toHaveAttribute('data-open-target', 'open_releases')
  await page.getByRole('button', { name: '打开目录' }).click()
  await expect(page.locator('html')).toHaveAttribute('data-open-target', 'open_upgrade_backups')
  await expect(idle).toHaveValue('23')
})
test('没有升级快照时不显示无效的备份入口', async ({ page }) => {
  await open(page, 'empty')
  await go(page, 5)
  await expect(page.getByRole('button', { name: '打开目录' })).toHaveCount(0)
  await expect(page.getByRole('button', { name: '查看新版' })).toBeEnabled()
})
test('七页可用，宽度不溢出', async ({ page }) => {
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
test('大窗口可同时查看流量额度和多行排行，首页示例只使用合成数据', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 1060 })
  await open(page)
  await go(page, 2)
  await expect(page.getByText('Steam', { exact: true })).toBeInViewport()
  await expect(page.getByText('微信', { exact: true })).toBeInViewport()
  await expect(page.getByText('调整额度')).toBeInViewport()
  await page.screenshot({ path: 'artifacts/preview/network.png' })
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
  await expect(page.locator('html')).toHaveAttribute('data-submitted', 'false')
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
test('流量缺测精确到秒，未归属比例分通道计算，测速预热不显示虚假零速', async ({ page }) => {
  await open(page, 'networkQuality')
  await go(page, 2)
  const strip = page.locator('.status-strip')
  await expect(strip).toContainText('网卡覆盖 99.9% · 缺测 00:00:01')
  await expect(strip).toContainText('分应用覆盖 99.9% · 缺测 00:00:02')
  await expect(strip).toContainText('丢失事件 4')
  await expect(page.locator('.unassigned')).toHaveText('未归属 2.16 GiB（25%）')
  await expect(page.getByText(/正在等待完整测速样本/)).toBeVisible()
  await expect(page.locator('.speed-pair').first()).toHaveText('——')
  await page.getByRole('button', { name: '本机代理', exact: true }).click()
  await expect(page.locator('.unassigned')).toHaveCount(0)
  await expect(page.getByText('未知应用')).toHaveCount(0)
  await page.getByRole('button', { name: '网络收发', exact: true }).click()
  await expect(page.getByText('未知应用')).toBeVisible()
})
test('服务未连接仍显示整机用量', async ({ page }) => {
  await open(page, 'offline')
  await go(page, 2)
  await expect(page.getByText('重新连接')).toBeVisible()
  await expect(page.getByText(/分应用覆盖 0%/)).toBeVisible()
  await expect(page.getByText(/未安装 TtgNetwork/)).toBeVisible()
  await expect(page.getByText('所选时段缺少分应用采集数据')).toBeVisible()
  await expect(page.getByText(/丢失事件 —/)).toBeVisible()
  await expect(page.getByRole('button', { name: '安装网络服务' })).toBeEnabled()
  await expect(page.getByText('8.63 GiB', { exact: true }).first()).toBeVisible()
  await page.screenshot({ path: 'artifacts/preview/offline.png' })
})

test('流量页只在点击后请求安装，服务恢复不会虚构历史', async ({ page }) => {
  await open(page, 'offline')
  await go(page, 2)
  const root = page.locator('html')
  await page.getByRole('button', { name: '重新连接' }).click()
  expect(await root.getAttribute('data-service-requests')).toBeNull()
  await page.getByRole('button', { name: '安装网络服务' }).click()
  await expect(root).toHaveAttribute('data-service-requests', '1')
  await expect(page.locator('.status-strip')).toContainText('分应用采集正常')
  await expect(page.getByText('所选时段缺少分应用采集数据')).toBeVisible()
  await expect(page.getByRole('button', { name: '安装网络服务' })).toHaveCount(0)
})

test('修复网络服务保留设置草稿，取消确认后仍可重试', async ({ page }) => {
  await open(page, 'offline')
  await page.evaluate(() => {
    document.documentElement.dataset.serviceStatus = 'damaged'
    document.documentElement.dataset.cancelSetup = 'yes'
  })
  await go(page, 5)
  const idle = page.getByRole('spinbutton', { name: /空闲判定/ })
  await idle.fill('23')
  await expect(page.getByText(/服务文件缺失/)).toBeVisible()
  const button = page.getByRole('button', { name: '修复网络服务' })
  await button.click()
  await expect(page.getByRole('alert')).toContainText('已取消管理员确认')
  await expect(button).toBeEnabled()
  await expect(idle).toHaveValue('23')
  await page.evaluate(() => {
    delete document.documentElement.dataset.cancelSetup
  })
  await button.click()
  await expect(page.locator('.network-service')).toContainText('服务已启动')
  await expect(idle).toHaveValue('23')
  await expect(page.locator('html')).toHaveAttribute('data-service-requests', '2')
})

test('服务冲突、组件未校验和受限账户均不提供提权入口', async ({ page }) => {
  await open(page, 'offline')
  await go(page, 5)
  for (const [value, text] of [
    ['conflict', '同名服务'],
    ['restricted', '无法查询服务'],
    ['unverified', '完整安装包'],
  ]) {
    await page.evaluate((v) => {
      document.documentElement.dataset.serviceStatus = v
    }, value)
    await page.getByRole('button', { name: '刷新状态' }).click()
    await expect(page.locator('.network-service')).toContainText(text)
    await expect(page.getByRole('button', { name: /安装网络服务|修复网络服务/ })).toHaveCount(0)
  }
  expect(await page.locator('html').getAttribute('data-service-requests')).toBeNull()
})

test('采集选项待保存时提示用户，安装成功不擅自开启采集', async ({ page }) => {
  await open(page, 'offline')
  await go(page, 5)
  const checkbox = page.getByRole('checkbox', { name: /分应用网络采集/ })
  await checkbox.uncheck()
  const install = page.getByRole('button', { name: '安装网络服务' })
  await expect(install).toBeDisabled()
  await page.getByRole('button', { name: '保存设置' }).click()
  await install.click()
  await expect(page.locator('.network-service')).toContainText('服务已启动')
  await expect(checkbox).not.toBeChecked()
  await expect(page.getByText('分应用采集已关闭').first()).toBeVisible()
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
  await expect(page.getByRole('columnheader', { name: /3 秒均速/ })).toBeVisible()
  await expect(page.getByText(/均速约延迟 2 秒/)).toBeVisible()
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

test('网站默认关闭，首次预览无法授权，取消不会启动记录', async ({ page }) => {
  await open(page, 'fresh')
  await page.getByText('先看看').click()
  await go(page, 6)
  await expect(page.getByRole('button', { name: '网站设置' })).toBeDisabled()
  await expect(page.getByRole('button', { name: '设置域名统计' })).toBeDisabled()
  await page.getByRole('button', { name: '首次设置' }).click()
  await page.getByRole('button', { name: '开始记录' }).click()
  await expect(page.locator('.web-status')).toContainText('已关闭')
  await expect(page.getByRole('button', { name: '清除全部网站记录' })).toHaveCount(0)
  await expect(page.locator('.toast')).toHaveCount(0)
  await page.screenshot({ path: 'artifacts/preview/web-off.png' })
  await page.getByRole('button', { name: '设置网页明细' }).click()
  const dialog = page.getByRole('dialog', { name: '网站统计设置' })
  await expect(dialog).toContainText('搜索词')
  await dialog.getByRole('button', { name: '取消' }).click()
  await expect(page.locator('.web-status')).toContainText('已关闭')
})

test('网站名单为空不能启用仅记录，非法网址会保留输入便于更正', async ({ page }) => {
  await open(page)
  await page.keyboard.press('Control+7')
  await expect(page.locator('h1')).toHaveText('网站统计')
  await page.getByRole('button', { name: '设置域名统计' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button', { name: '仅记录这些网站' }).click()
  const save = dialog.getByRole('button', { name: '保存网站设置' })
  await expect(save).toBeDisabled()
  const domains = dialog.getByLabel('网站域名名单')
  await domains.fill('https://example.com/test')
  await save.click()
  await expect(dialog).toContainText('有效域名')
  await expect(domains).toHaveValue('https://example.com/test')
  await domains.fill('EXAMPLE.COM,example.com\nexample.org')
  await save.click()
  await expect(dialog).not.toBeVisible()
  await expect(page.locator('.web-status')).toContainText('仅记录 2 个域名')
  await expect(page.locator('.web-empty')).toContainText('还没有网站记录')
  await expect(page.locator('.web-summary')).toHaveCount(0)
  await page.keyboard.press('Control+6')
  await expect(page.locator('h1')).toHaveText('设置')
  await page.getByRole('button', { name: '网站设置' }).click()
  await expect(domains).toHaveValue('example.com\nexample.org')
  await dialog.getByRole('button', { name: /记录具体网页/ }).click()
  await expect(page.locator('.toast')).toHaveCount(0)
  await page.screenshot({ path: 'artifacts/preview/web-settings.png' })
  await save.click()
  await expect(dialog).not.toBeVisible()
  await page.getByRole('button', { name: '保存设置' }).click()
  await go(page, 6)
  await expect(page.locator('.web-status')).toContainText('记录具体网页')
})

test('网站与设置不扫描普通报表，离开后迟到的网站结果不能覆盖当前数据', async ({ page }) => {
  await open(page, 'webHistory')
  const root = page.locator('html')
  await expect(root).toHaveAttribute('data-reads', '1')
  await go(page, 5)
  await expect(root).toHaveAttribute('data-reads', '1')
  await root.evaluate((el) => el.setAttribute('data-delay-web', 'yes'))
  await go(page, 6)
  await expect(root).toHaveAttribute('data-web-reads', '1')
  await expect(root).toHaveAttribute('data-reads', '1')
  await go(page, 1)
  await expect(page.locator('tbody')).toContainText('Chrome')
  await page.evaluate(() => document.dispatchEvent(new Event('finish-web')))
  await expect(root).toHaveAttribute('data-web-returned', 'yes')
  await expect(page.locator('tbody')).toContainText('Chrome')
  await expect(page.getByText('learn.example.com')).toHaveCount(0)
  await root.evaluate((el) => el.removeAttribute('data-delay-web'))
  await go(page, 6)
  await expect(root).toHaveAttribute('data-web-reads', '2')
  await expect(page.getByRole('listitem').first()).toContainText('learn.example.com')
})

test('隐藏时停止实时轮询，恢复后立即重取当日数据且不累积定时器', async ({ page }) => {
  await page.clock.install()
  await open(page)
  // 模拟 WebView2 隐藏和恢复的可见性事件，仅改变本测试页面。
  const visible = (shown: boolean) =>
    page.evaluate((value) => {
      Object.defineProperty(document, 'hidden', { configurable: true, value: !value })
      document.dispatchEvent(new Event('visibilitychange'))
    }, shown)
  const root = page.locator('html')
  await visible(false)
  const reads = Number(await root.getAttribute('data-live-reads'))
  const reports = Number(await root.getAttribute('data-reads'))
  await page.clock.runFor(15000)
  await expect(root).toHaveAttribute('data-live-reads', String(reads))
  await visible(true)
  await expect(root).toHaveAttribute('data-reads', String(reports + 1))
  await page.clock.runFor(2000)
  await expect(root).toHaveAttribute('data-live-reads', String(reads + 3))
})

test('网站和网页按真实标识分组，跨浏览器合并同一页并可独立筛选', async ({ page }) => {
  await open(page, 'webHistory')
  await go(page, 6)
  const items = page.getByRole('listitem')
  await expect(items).toHaveCount(6)
  await expect(items.first()).toContainText('learn.example.com')
  await expect(items.first()).toContainText('00:59:15')
  await page.screenshot({ path: 'artifacts/preview/web.png' })
  await items.first().getByRole('button').click()
  await expect(items).toHaveCount(3)
  await expect(items.first()).toContainText('特征向量')
  await expect(items.first()).toContainText('00:36:40')
  await expect(items.last()).toContainText('仅记录域名的时段')
  await expect(items.first()).not.toContainText('#111111')
  await page.mouse.move(5, 5)
  await page.screenshot({ path: 'artifacts/preview/web-pages.png' })
  await page.getByLabel('浏览器筛选').selectOption('msedge')
  await expect(items).toHaveCount(1)
  await expect(items.first()).toContainText('00:03:05')
  await page.getByRole('button', { name: '全部网站', exact: true }).click()
  await expect(items).toHaveCount(2)
  await page.getByLabel('浏览器筛选').selectOption('')
  await page.getByRole('button', { name: '按网页' }).click()
  await expect(items).toHaveCount(8)
  await page.getByLabel('搜索域名或标题').fill('论文')
  await expect(items).toHaveCount(1)
  await expect(items.first()).toContainText('访谈提纲')
  await page.getByLabel('搜索域名或标题').fill('')
  await page.getByLabel('网站排序').selectOption('segments')
  await expect(items.first()).toContainText('周末旅行')
  await page.getByRole('button', { name: '前一天' }).click()
  await expect(page.locator('.web-empty')).toContainText('还没有网站记录')
  await page.getByRole('button', { name: '后一天' }).click()
  await expect(items).toHaveCount(8)
})

test('网页时长切换同步总数、排序、占比，空闲和输入未知不混淆', async ({ page }) => {
  await open(page, 'webNight')
  await go(page, 6)
  const items = page.getByRole('listitem')
  const total = page.locator('.web-total')
  const basis = page.getByRole('group', { name: '网页时长口径' })
  const search = page.getByLabel('搜索域名或标题')
  await expect(total).toContainText('活跃总时长')
  await expect(total).toContainText('01:17:15')
  await expect(items.first()).toContainText('learn.example.com')
  await expect(items.filter({ hasText: 'video.example.com' }).locator('.web-share')).toHaveText('0%')
  await search.fill('video.example.com')
  await expect(total).toContainText('00:00:00')
  await expect(items.first().locator('.web-share')).toHaveText('—')
  await search.fill('example.net')
  await expect(total).toContainText('—')
  await search.fill('')
  await basis.getByText('前台时长').click()
  await expect(items.first()).toContainText('video.example.com')
  await expect(items.first().locator('.web-share')).toHaveText('84%')
  await items.first().getByRole('button').click()
  await expect(total).toContainText('09:00:00')
  await go(page, 0)
  await go(page, 6)
  await expect(basis.getByText('前台时长')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('.web-status')).not.toContainText('仅活跃')
})

test('只记录活跃时段需保存才生效，切换时长口径不改变授权和历史', async ({ page }) => {
  await open(page, 'webHistory')
  await go(page, 6)
  const options = page.getByRole('button', { name: '网站设置' })
  const check = page.getByRole('checkbox', { name: /只记录活跃时段/ })
  const dialog = page.getByRole('dialog')
  await options.click()
  await expect(check).not.toBeChecked()
  await check.check()
  await dialog.getByRole('button', { name: '取消' }).click()
  await options.click()
  await expect(check).not.toBeChecked()
  await check.check()
  await dialog.getByRole('button', { name: '保存网站设置' }).click()
  await expect(page.locator('.web-status')).toContainText('仅活跃')
  await page.getByRole('button', { name: '前台时长', exact: true }).click()
  await expect(page.locator('.web-total')).toContainText('02:23:44')
  await options.click()
  await expect(check).toBeChecked()
})

test('停用后保留历史，清除指定域名和全部网站互不混淆', async ({ page }) => {
  await open(page, 'webHistory')
  await go(page, 6)
  await page.getByRole('button', { name: '暂停记录' }).click()
  await expect(page.locator('.web-status')).toContainText('已随主记录暂停')
  await page.getByRole('button', { name: '继续记录' }).click()
  await page.getByRole('button', { name: '网站设置' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button', { name: /已关闭/ }).click()
  await dialog.getByRole('button', { name: '保存网站设置' }).click()
  await expect(page.locator('.web-status')).toContainText('已关闭')
  const items = page.getByRole('listitem')
  await expect(items).toHaveCount(6)
  await items.first().getByRole('button').click()
  await page.getByRole('button', { name: '清除此网站记录' }).click()
  await expect(items).toHaveCount(5)
  await expect(page.locator('.web-list')).not.toContainText('learn.example.com')
  await page.getByRole('button', { name: '清除全部网站记录' }).click()
  await expect(items).toHaveCount(0)
  await expect(page.getByRole('button', { name: '设置网页明细' })).toBeVisible()
  await go(page, 1)
  await expect(page.locator('tbody tr').first()).toBeVisible()
})

test('从浏览器详情查看网站自动筛选，并提示隐藏清理的后果', async ({ page }) => {
  await open(page, 'webHistory')
  await go(page, 1)
  await page.locator('tbody tr').first().click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('button', { name: '网站统计' }).click()
  await expect(page.getByLabel('浏览器筛选')).toHaveValue('chrome')
  await expect(page.getByRole('listitem')).toHaveCount(5)
  await go(page, 1)
  await page.locator('tbody tr').first().click()
  await dialog.getByRole('checkbox').check()
  await dialog.getByText('保存规则').click()
  await expect(dialog).toContainText('网站记录也会被永久清除')
})

test('最小窗口与放大布局下的网站记录和授权控件可达', async ({ page }) => {
  await open(page, 'webHistory')
  await go(page, 6)
  await page.getByRole('button', { name: '按网页' }).click()
  for (const [width, height] of [
    [1280, 820],
    [1000, 675],
    [800, 500],
    [660, 420],
  ]) {
    await page.setViewportSize({ width, height })
    for (const selector of ['nav', 'main', '.web-list', '.web-summary']) {
      expect(
        await page.locator(selector).evaluate((e) => e.scrollWidth - e.clientWidth),
        selector,
      ).toBeLessThanOrEqual(1)
    }
    expect(
      await page.locator('nav').evaluate((e) => e.scrollHeight - e.clientHeight),
    ).toBeLessThanOrEqual(1)
    if (width === 660) await page.screenshot({ path: 'artifacts/preview/web-small.png' })
    await page.getByRole('button', { name: '网站设置' }).click()
    const dialog = page.getByRole('dialog')
    expect(await dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1)
    await dialog.getByRole('button', { name: '取消' }).click()
  }
})

test('同名网页分别计时，搜索标题后仍只展示相关页面', async ({ page }) => {
  await open(page, 'webDuplicates')
  await go(page, 6)
  const input = page.getByLabel('搜索域名或标题')
  await input.fill('特征向量')
  const items = page.getByRole('listitem')
  await expect(items).toHaveCount(1)
  await items.first().getByRole('button').click()
  await expect(input).toHaveValue('特征向量')
  await expect(items).toHaveCount(2)
  await expect(items.nth(0)).toContainText('#111111')
  await expect(items.nth(1)).toContainText('#222222')
  await expect(items.nth(0)).toContainText('00:36:40')
  await expect(items.nth(1)).toContainText('00:18:50')
  await page.getByRole('button', { name: '全部网站', exact: true }).click()
  await page.getByRole('button', { name: '按网页' }).click()
  await page.setViewportSize({ width: 660, height: 420 })
  await expect(page.locator('.web-page-name').filter({ hasText: '很长的标题' })).toHaveCount(1)
  expect(
    await page.locator('.web-list').evaluate((e) => e.scrollWidth - e.clientWidth),
  ).toBeLessThanOrEqual(1)
})
