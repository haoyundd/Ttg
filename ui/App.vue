<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Globe,
  LayoutDashboard,
  PanelsTopLeft,
  ArrowDownUp,
  Clock3,
  ChartColumnBig,
  Settings2,
  Pause,
  Play,
  Minus,
  Square,
  X,
  Search,
  Database,
  ShieldCheck,
  TriangleAlert,
  RefreshCw,
} from 'lucide-vue-next'
import { page, go } from './session'
import {
  cfg,
  welcome,
  today,
  live,
  loading,
  recording,
  recordState,
  networkText,
  detail,
  error,
  busy,
  initialize,
  dispose,
  toggle,
  focusSearch,
  toast,
  refresh,
} from './session'
import { calendar } from './format'
import RangePicker from './components/RangePicker.vue'
import Overview from './pages/Overview.vue'
import Apps from './pages/Apps.vue'
import Network from './pages/Network.vue'
import Timeline from './pages/Timeline.vue'
import Report from './pages/Report.vue'
import Settings from './pages/Settings.vue'
import Web from './pages/Web.vue'
import AppDetail from './pages/AppDetail.vue'
import Welcome from './pages/Welcome.vue'
import UpdatePrompts from './components/UpdatePrompts.vue'

const pages = {
  overview: {
    label: '概览',
    title: '使用概览',
    caption: 'OVERVIEW',
    icon: LayoutDashboard,
    view: Overview,
  },
  apps: { label: '应用', title: '应用统计', caption: 'APPLICATIONS', icon: PanelsTopLeft, view: Apps },
  web: { label: '网站', title: '网站统计', caption: 'WEB ACTIVITY', icon: Globe, view: Web },
  network: { label: '流量', title: '网络流量', caption: 'NETWORK', icon: ArrowDownUp, view: Network },
  timeline: { label: '时间轴', title: '时间轴', caption: 'TIMELINE', icon: Clock3, view: Timeline },
  report: { label: '报告', title: '使用报告', caption: 'REPORTS', icon: ChartColumnBig, view: Report },
  settings: { label: '设置', title: '设置', caption: 'PREFERENCES', icon: Settings2, view: Settings },
}
// 保留旧版 Ctrl+1 至 Ctrl+6 的顺序，避免用户按习惯操作时打开网站历史。
const shortcuts: (keyof typeof pages)[] = [
  'overview',
  'apps',
  'network',
  'timeline',
  'report',
  'settings',
  'web',
]
const current = computed(() => pages[page.value])
const native = getCurrentWindow
function keyboard(e: KeyboardEvent) {
  if (document.querySelector('dialog[open]')) return
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault()
    void focusSearch()
  }
  if (e.ctrlKey && /^[1-7]$/.test(e.key)) {
    e.preventDefault()
    go(shortcuts[Number(e.key) - 1])
  }
  if (e.key === 'F5') {
    e.preventDefault()
    void refresh()
  }
}
onMounted(() => {
  void initialize()
  window.addEventListener('keydown', keyboard)
})
onBeforeUnmount(() => {
  dispose()
  window.removeEventListener('keydown', keyboard)
})
</script>
<template>
  <div class="shell">
    <header class="titlebar" data-tauri-drag-region>
      <div class="brand" data-tauri-drag-region>
        <img src="/ttg.svg" alt="" width="28" height="28" /><b>TTG</b> 使用统计
        <span v-if="cfg" class="version">v{{ cfg.version }}</span>
      </div>
      <span class="spacer" data-tauri-drag-region />
      <button class="quick-search" title="搜索应用 (Ctrl + K)" @click="focusSearch">
        <Search /> 搜索应用 <kbd>Ctrl K</kbd>
      </button>
      <span class="state"><i class="lamp" :class="{ active: recording }" />{{ recordState }}</span>
      <div class="win-buttons">
        <button aria-label="最小化" title="最小化" @click="native().minimize()"><Minus /></button>
        <button aria-label="最大化或还原" title="最大化或还原" @click="native().toggleMaximize()">
          <Square :size="14" />
        </button>
        <button
          aria-label="关闭窗口"
          :title="cfg?.prefs.started && cfg.prefs.closeToTray ? '关闭到托盘' : '退出'"
          @click="native().close()"
        >
          <X />
        </button>
      </div>
    </header>
    <nav aria-label="主导航">
      <div class="palette" aria-hidden="true"><i /><i /><i /></div>
      <button
        v-for="(item, id) in pages"
        :key="id"
        :class="{ selected: page === id }"
        :aria-current="page === id ? 'page' : undefined"
        :title="item.title + '  Ctrl+' + (shortcuts.indexOf(id) + 1)"
        @click="go(id)"
      >
        <component :is="item.icon" :size="21" /><span>{{ item.label }}</span>
      </button>
    </nav>
    <main>
      <div class="page-head">
        <div class="heading">
          <h1>{{ current.title }}</h1>
          <span class="caption">{{ current.caption }}</span>
        </div>
        <span class="dateline">{{ calendar(today) }}</span>
        <span class="spacer" />
        <RangePicker v-if="page !== 'settings'" />
        <button v-if="welcome.preview" class="primary record" @click="welcome.preview = false">
          <Play />首次设置
        </button>
        <button v-else-if="page !== 'settings'" class="primary record" :disabled="busy" @click="toggle">
          <RefreshCw v-if="live?.error" /><Pause v-else-if="recording" /><Play v-else />{{
            live?.error ? '重试' : recording ? '暂停记录' : '继续记录'
          }}
        </button>
      </div>
      <div v-if="welcome.preview" class="warning" role="status">
        <ShieldCheck />正在预览，尚未开始记录或设置登录启动。点击「首次设置」可导入旧记录并开始。
      </div>
      <div v-if="error || live?.error" class="warning" role="alert">
        <TriangleAlert /> <span>{{ error || live?.error }}</span><span class="spacer" />
        <button v-if="!cfg" @click="initialize">重试</button
        ><button v-else-if="error" @click="error = ''">关闭</button>
      </div>
      <component :is="current.view" v-if="cfg && live" />
      <div v-else class="empty">正在读取本地数据…</div>
    </main>
    <footer>
      <span><Database />本地存储</span
      ><span><i class="lamp" :class="{ active: live?.network === 'live' }" />{{ networkText }}</span>
      <span v-if="live?.lastAlert" class="alert-text">{{ live.lastAlert }}</span>
      <span class="spacer" />
      <span class="foot-hint"><ShieldCheck />数据仅保存在本机</span>
      <i class="grip" :class="{ loading }" />
    </footer>
    <Welcome v-if="cfg && !cfg.prefs.started && !welcome.preview" />
    <UpdatePrompts v-if="cfg?.prefs.started" />
    <AppDetail v-if="detail" :key="detail" />
    <div v-if="toast" role="status" class="toast raised">{{ toast }}</div>
  </div>
</template>
