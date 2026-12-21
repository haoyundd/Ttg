import { computed, nextTick, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import type { Browser, Config, Data, Live, Page, Query, Row, Rule, Settings, WebData } from './models'
import { shift } from './format'

// 首次预览只切换前端界面。保留用户勾选，确认开始前不写设置、不创建自启动项。
export const welcome = ref({
  preview: false,
  autostart: true,
  network: true,
  imported: false,
  autoUpdates: false,
})
export const page = ref<Page>('overview')
export const webBrowser = ref<Browser | ''>('')
export const range = ref<'today' | 'yesterday' | 'week' | 'month' | 'custom'>('today')
export const custom = ref({ first: '', last: '' })
export const cfg = shallowRef<Config>()
export const live = shallowRef<Live>()
export const data = shallowRef<Data>()
export const webData = shallowRef<WebData>()
export const detail = ref('')
export const busy = ref(false)
export const error = ref('')
export const loading = ref(false)
export const toast = ref('')
export const search = ref('')
export const prefs = computed(() => cfg.value?.prefs)
export const report = computed(() => data.value?.report)
export const total = computed(() => report.value?.total)
export const today = computed(() => live.value?.today ?? new Date().toISOString().slice(0, 10))
export const recording = computed(() => !!live.value?.recording)
export const recordState = computed(() =>
  live.value?.error
    ? '采集已停'
    : !live.value?.started
      ? '尚未开始'
      : recording.value
        ? '正在记录'
        : '已暂停',
)
export const networkText = computed(
  () =>
    ({
      disabled: '分应用采集已关闭',
      paused: '网络采集已暂停',
      offline: '分应用服务未连接',
      connecting: '正在连接服务',
      live: '分应用采集正常',
    })[live.value?.network ?? 'paused'],
)
export const hasDevice = computed(() => !!total.value?.net.device)
export const hasApps = computed(
  () =>
    !!total.value?.net.perapp ||
    Object.values(report.value?.apps ?? {}).some(
      (v) => v.traffic.direct.tx + v.traffic.direct.rx + v.traffic.proxy.rx + v.traffic.proxy.tx > 0,
    ),
)
export const rate = computed(() => live.value?.rates.at(-1)?.bytes)
export const dateRange = computed(() => {
  const d = today.value
  if (range.value === 'custom' && custom.value.first && custom.value.last) return custom.value
  if (range.value === 'yesterday') return { first: shift(d, -1), last: shift(d, -1) }
  return { first: shift(d, range.value === 'week' ? -6 : range.value === 'month' ? -29 : 0), last: d }
})
export const singleDay = computed(() => dateRange.value.first === dateRange.value.last)
export const includesToday = computed(
  () => dateRange.value.first <= today.value && dateRange.value.last >= today.value,
)
export const query = computed<Query>(() => ({
  ...dateRange.value,
  timeline: page.value === 'timeline',
  compare: page.value === 'report',
  app: null,
}))

export function display(key: string) {
  if (key === ':private') return '已隐藏应用'
  if (key === ':unknown') return '未知应用'
  if (key === ':system') return '系统服务'
  return prefs.value?.rules[key]?.label || key
}
export const rows = computed<Row[]>(() =>
  Object.entries(report.value?.apps ?? {}).map(([key, value]) => ({
    key,
    name: display(key),
    category: prefs.value?.rules[key]?.category || '',
    value,
  })),
)
export const sortedTime = computed(() =>
  rows.value.filter((r) => r.value.screen > 0).sort((a, b) => b.value.screen - a.value.screen),
)
export function showApp(key: string) {
  if (key && !key.startsWith(':')) detail.value = key
}

let noticeTimer: number | undefined
export function notify(text: string) {
  toast.value = text
  window.clearTimeout(noticeTimer)
  noticeTimer = window.setTimeout(() => {
    toast.value = ''
  }, 3200)
}
export const go = (id: Page, browser: Browser | '' = '') => {
  // 离开网站页立即释放标题数据，避免等待下个报表响应时仍保留明细。
  if (id !== 'web') webData.value = undefined
  webBrowser.value = browser
  page.value = id
  detail.value = ''
  void nextTick(() => document.querySelector('main')?.scrollTo(0, 0))
}
export const focusSearch = async () => {
  go('apps')
  await nextTick()
  document.querySelector<HTMLInputElement>('#app-search')?.focus()
}

// 报表请求带序号，快速切换页面、日期时丢弃过时结果。
let generation = 0
let lastQuery: Query | undefined
export async function refresh() {
  if (!live.value || !cfg.value) return
  const seq = ++generation
  const requested = query.value
  lastQuery = requested
  // 日期变化时不能把上一段记录挂在新的日期标题下。设置页只使用配置，无需重新扫描历史。
  if (data.value?.report.first !== requested.first || data.value?.report.last !== requested.last) {
    data.value = undefined
  }
  if (page.value === 'settings') {
    data.value = undefined
    loading.value = false
    return
  }
  loading.value = true
  try {
    if (page.value === 'web') {
      data.value = undefined
      const result = await invoke<WebData>('web_report', { first: requested.first, last: requested.last })
      if (seq === generation && page.value === 'web' && requested === query.value) webData.value = result
    } else {
      const result = await invoke<Data>('report', { query: requested })
      if (seq === generation && requested === query.value) data.value = result
    }
  } catch (e) {
    if (seq === generation) error.value = String(e)
  } finally {
    if (seq === generation) loading.value = false
  }
}
export async function reload() {
  polling = undefined
  const [config, state] = await Promise.all([invoke<Config>('config'), invoke<Live>('live')])
  cfg.value = config
  live.value = state
  await refresh()
}
let timer: number | undefined
let polling: symbol | undefined
let ticks = 0
// 暂停、设置保存或窗口隐藏会废弃进行中的读取，迟到的响应不能把界面状态改回去。
async function poll(resumed = false) {
  if (polling || busy.value || document.hidden) return
  const token = Symbol()
  polling = token
  try {
    const next = await invoke<Live>('live')
    if (polling !== token || busy.value) return
    const prior = live.value
    if (next.recording !== prior?.recording || next.started !== prior?.started) {
      const config = await invoke<Config>('config')
      if (polling !== token || busy.value) return
      cfg.value = config
      live.value = next
      await refresh()
      return
    }
    live.value = next
    if (
      (resumed || ++ticks % (singleDay.value ? 5 : 30) === 0) &&
      includesToday.value &&
      next.recording &&
      !loading.value &&
      page.value !== 'settings'
    ) {
      await refresh()
    }
  } catch (e) {
    if (polling === token) error.value = String(e)
  } finally {
    if (polling === token) polling = undefined
  }
}

// WebView 最小化时彻底停掉轮询。恢复时立即同步托盘操作和跨日后的数据。
function visibilityChanged() {
  window.clearInterval(timer)
  timer = undefined
  polling = undefined
  if (!document.hidden) {
    void poll(true)
    timer = window.setInterval(poll, 1000)
  }
}

export async function initialize() {
  try {
    error.value = ''
    await reload()
    document.addEventListener('visibilitychange', visibilityChanged)
    if (timer === undefined && !document.hidden) timer = window.setInterval(poll, 1000)
  } catch (e) {
    error.value = String(e)
  }
}
export function dispose() {
  document.removeEventListener('visibilitychange', visibilityChanged)
  window.clearInterval(timer)
  window.clearTimeout(noticeTimer)
  timer = undefined
  polling = undefined
  generation++
  webData.value = undefined
}
watch(query, (next, previous) => {
  if (next.first !== previous.first || next.last !== previous.last) webData.value = undefined
  // 首次载入和状态同步会主动刷新，不重复提交同一份报表请求。
  if (next !== lastQuery) void refresh()
})

// 写操作只由明确的用户交互触发。异步失败时保留界面输入以便修改和重试。
export async function action(fn: () => Promise<unknown>, message?: string) {
  if (busy.value) return false
  busy.value = true
  polling = undefined
  generation++
  loading.value = false
  error.value = ''
  try {
    const result = await fn()
    await reload()
    if (message && result !== false) notify(message)
    return true
  } catch (e) {
    error.value = String(e)
    return false
  } finally {
    busy.value = false
  }
}
// 只有首次引导和实际修改开关时才提交授权。别名、额度等普通修改不携带联网选择。
export async function save(
  settings: Settings,
  autostart: boolean | null = null,
  autoUpdates: boolean | null = null,
) {
  return action(() => invoke('configure', { prefs: settings, autostart, autoUpdates }), '设置已保存')
}
export async function saveRule(key: string, rule: Rule) {
  if (!prefs.value) return false
  return save({ ...prefs.value, rules: { ...prefs.value.rules, [key]: rule } })
}
export function toggle() {
  return action(() => invoke(live.value?.error ? 'retry' : 'toggle'))
}
export function retry() {
  return action(() => invoke('retry'), '正在重新连接')
}
export function saveFile(backup = false) {
  return action(
    () =>
      invoke('save_file', {
        query: backup ? null : { ...query.value, timeline: false, compare: false },
      }),
    backup ? '数据库已备份' : 'CSV 已导出',
  )
}
