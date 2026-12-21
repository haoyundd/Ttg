<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  ArrowLeft,
  ChevronRight,
  ChartNoAxesColumn,
  Globe,
  History,
  PanelsTopLeft,
  Search,
  Settings2,
  ShieldCheck,
  Trash2,
  Clock3,
} from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import WebEmblem from '../components/WebEmblem.vue'
import WebOptions from '../components/WebOptions.vue'
import {
  action,
  busy,
  webData as data,
  live,
  loading,
  prefs,
  webBrowser,
  welcome,
  singleDay,
} from '../session'
import { duration, clock, monthDay, percent, pad } from '../format'
import {
  browserNames,
  groupVisits,
  pageLabel,
  preferredMetric,
  rememberMetric,
  webModes,
  webSeconds,
  type WebGroup,
  type WebMetric,
} from '../web'
import type { WebMode } from '../models'

const mode = computed(() => prefs.value!.web.mode)
const all = computed(() => data.value?.web ?? [])
const dialog = ref<WebMode>()
const host = ref('')
const byPage = ref(false)
const pages = computed(() => !!host.value || byPage.value)
const search = ref('')
const metric = ref<WebMetric>(preferredMetric())
const secondary = computed<WebMetric>(() => (metric.value === 'active' ? 'screen' : 'active'))
const metricNames = { active: '活跃', screen: '前台' }
const sort = ref<'time' | 'lastSeen' | 'segments'>('time')
const limit = ref(50)

// 识别状态仅显示上一次结果，不把地址写入全局标题、托盘或通知。
const status = computed(() => {
  const s = live.value!
  switch (s.webStatus) {
    case 'off':
      return '不会读取浏览器地址栏'
    case 'paused':
      return '已随主记录暂停'
    case 'inactive':
      return '上次未检测到活跃输入，已跳过'
    case 'observed':
      return s.lastWeb
        ? '最近识别 ' + monthDay(s.lastWeb) + ' ' + clock(s.lastWeb, true)
        : '已识别普通窗口'
    case 'skipped':
      return '上次页面已跳过'
    case 'unavailable':
      return '上次读取失败，将自动重试'
    default:
      return '等待前台浏览器'
  }
})
const filters = computed(() => {
  const q = search.value.trim().toLowerCase()
  return all.value.filter(
    (r) =>
      (!webBrowser.value || r.browser === webBrowser.value) &&
      (!host.value || r.host === host.value) &&
      (!q || r.host.includes(q) || r.title.toLowerCase().includes(q)),
  )
})
// 排名、时长和比例取同一口径。未知时长排在确认为零的行之后。
const groups = computed(() => {
  const order = sort.value
  const score = (item: WebGroup) =>
    order === 'time' ? (webSeconds(item, metric.value) ?? -1) : item[order]
  return groupVisits(filters.value, pages.value).sort(
    (a, b) => score(b) - score(a) || b.screen - a.screen || a.key.localeCompare(b.key),
  )
})
const summary = computed(() => {
  let screen = 0,
    active = 0,
    idle = 0
  const hosts = new Set<string>(),
    ids = new Set<string>()
  for (const item of filters.value) {
    screen += item.screen
    active += item.active
    idle += item.idle
    hosts.add(item.host)
    if (item.pageId) ids.add(item.pageId)
  }
  return { screen, active, idle, unknown: screen - active - idle, hosts: hosts.size, pages: ids.size }
})
const detailsKnown = computed(() => summary.value.idle + summary.value.active > 0)
const hidden = computed(() =>
  webBrowser.value
    ? prefs.value?.rules[webBrowser.value]?.hidden
    : prefs.value?.rules.chrome?.hidden && prefs.value?.rules.msedge?.hidden,
)

// 没有活跃分母时不画比例条，避免空闲/缺测显示成「小于 1%」。
function share(seconds: number | null) {
  const base = summary.value[metric.value]
  if (!base || seconds === null) return '—'
  if (!seconds) return '0%'
  return (percent(seconds, base) || '<1') + '%'
}
watch(metric, rememberMetric)
watch([host, byPage, webBrowser, search, sort, metric], () => {
  limit.value = 50
})
// 进入域名明细时保留所选浏览器和日期。
function drill(domain: string) {
  host.value = domain
  // 按标题找到的网站，进入后仍只展示相关页面。按域名找到的网站则展示整个站点。
  if (domain.includes(search.value.trim().toLowerCase())) search.value = ''
}
// 返回全站视图时清除可能含有网页标题的搜索框。
function back() {
  host.value = ''
  byPage.value = false
  search.value = ''
}
// 原生端要求再次确认。取消时继续保留用户正在看的筛选结果。
async function erase() {
  const target = host.value || null
  await action(
    async () => {
      const ok = await invoke<boolean>('clear_web', { host: target })
      if (ok) {
        data.value = undefined
        back()
      }
      return ok
    },
    target ? '已清除该网站的记录' : '已清除全部网站记录',
  )
}
</script>

<template>
  <div class="stack web-page">
    <div class="web-status raised row">
      <i class="lamp" :class="{ active: mode !== 'off' && live?.recording }" />
      <strong>{{ webModes[mode] }}</strong>
      <span v-if="mode !== 'off' && prefs?.web.activeOnly" class="badge active">仅活跃</span>
      <span class="web-readout">{{ status }}</span>
      <span class="spacer" />
      <span v-if="mode !== 'off' && prefs?.web.domains.length" class="web-policy"
        >{{ prefs?.web.onlyListed ? '仅记录' : '排除' }} {{ prefs?.web.domains.length }} 个域名</span
      >
      <button class="small" :disabled="busy || welcome.preview" @click="dialog = mode">
        <Settings2 />网站设置
      </button>
    </div>

    <div v-if="!data?.web && loading" class="empty" role="status">正在读取网站记录…</div>
    <PanelBox
      v-else-if="!all.length && mode === 'off'"
      title="浏览时间"
      caption="BROWSER TIME"
      :icon="Globe"
      class="web-onboard"
    >
      <div class="web-intro inset">
        <WebEmblem />
        <div>
          <span class="caption">CHROME &amp; EDGE</span>
          <h2>浏览器里的时间花在哪儿了？</h2>
          <p>
            在网站排行中查看每个域名的前台时长，或进一步区分看过的课程、视频和文章。无需安装浏览器扩展。
          </p>
        </div>
      </div>
      <div class="web-start">
        <article>
          <div class="row">
            <Globe :size="21" />
            <h2>只看网站</h2>
            <span class="badge active">推荐</span>
          </div>
          <p>按域名统计时长，保留浏览器名称和活动时段，不保存网页标题。</p>
          <button class="primary" :disabled="busy || welcome.preview" @click="dialog = 'sites'">
            设置域名统计<ChevronRight />
          </button>
        </article>
        <article>
          <div class="row">
            <PanelsTopLeft :size="21" />
            <h2>细分到网页</h2>
          </div>
          <p>额外保存标题和本地页面标识。标题可能包含搜索词等个人信息。</p>
          <button :disabled="busy || welcome.preview" @click="dialog = 'pages'">
            设置网页明细<ChevronRight />
          </button>
        </article>
      </div>
      <p class="row note">
        <ShieldCheck />保存设置后才开始统计，不读取已有浏览历史。网站时长已包含在应用时间内。
      </p>
    </PanelBox>

    <template v-else>
      <div v-if="mode === 'off'" class="warning">
        <ShieldCheck />当前只展示过去保存的记录，不再读取浏览器地址栏。
      </div>
      <div v-else-if="hidden" class="warning">
        <ShieldCheck />所选浏览器已隐藏。请在应用规则中取消隐藏后再记录。
      </div>
      <div v-else-if="live?.webStatus === 'unavailable'" class="warning">
        请使用普通权限的 Chrome 或 Edge 窗口。浏览器暂时无响应或工具栏结构不兼容时会跳过本次统计。
      </div>
      <PanelBox
        :title="host || '浏览时间'"
        :icon="host ? Globe : Clock3"
        :caption="host ? '' : 'BROWSER TIME'"
        class="web-results"
      >
        <template #tools>
          <button v-if="host" class="small" @click="back"><ArrowLeft />全部网站</button>
          <div v-else class="segmented">
            <button :aria-pressed="!byPage" :class="{ selected: !byPage }" @click="byPage = false">
              按网站
            </button>
            <button :aria-pressed="byPage" :class="{ selected: byPage }" @click="byPage = true">
              按网页
            </button>
          </div>
        </template>
        <div class="row table-tools">
          <label class="searchbox">
            <Search /><input
              v-model="search"
              type="search"
              autocomplete="off"
              aria-label="搜索域名或标题"
              placeholder="搜索域名或标题"
              spellcheck="false"
            />
          </label>
          <span class="spacer" />
          <select v-model="webBrowser" aria-label="浏览器筛选">
            <option value="">所有浏览器</option>
            <option value="chrome">Chrome</option>
            <option value="msedge">Edge</option>
          </select>
          <select v-model="sort" aria-label="网站排序">
            <option value="time">{{ metricNames[metric] }}时长优先</option>
            <option value="segments">片段数优先</option>
            <option value="lastSeen">最近使用优先</option>
          </select>
        </div>
        <template v-if="groups.length">
          <div class="web-basis row wrap">
            <div class="segmented" role="group" aria-label="网页时长口径">
              <button
                v-for="key in ['active', 'screen'] as const"
                :key="key"
                :class="{ selected: metric === key }"
                :aria-pressed="metric === key"
                @click="metric = key"
              >
                {{ metricNames[key] }}时长
              </button>
            </div>
            <span class="muted">{{
              metric === 'active'
                ? '按记录时的输入状态统计，扣除空闲和输入未知的时段。'
                : '包含已记录的空闲时段，适合回顾阅读和视频。'
            }}</span>
          </div>
          <section class="web-summary" aria-label="当前筛选汇总">
            <div class="web-total">
              <span>{{ metricNames[metric] }}总时长</span
              ><strong>{{ duration(webSeconds(summary, metric), true) }}</strong>
            </div>
            <div class="web-split">
              <div class="row">
                <span
                  >{{ metricNames[secondary] }}
                  <b>{{ duration(webSeconds(summary, secondary), true) }}</b></span
                >
                <span
                  >空闲 <b>{{ duration(detailsKnown ? summary.idle : null, true) }}</b></span
                >
              </div>
              <div
                class="web-meter"
                :title="
                  summary.unknown ? '输入状态未知 ' + duration(summary.unknown) : '活跃与空闲时间比例'
                "
              >
                <i :style="{ flex: summary.active }" /><i :style="{ flex: summary.idle }" /><i
                  :style="{ flex: summary.unknown }"
                />
              </div>
            </div>
            <div class="web-count">
              <span>网站</span><strong>{{ summary.hosts }}</strong>
            </div>
            <div class="web-count">
              <span>已识别网页</span><strong>{{ summary.pages || '—' }}</strong>
            </div>
          </section>
          <div class="web-rank-head row">
            <ChartNoAxesColumn />
            <h3>{{ pages ? '网页' : '网站' }}排行</h3>
            <span class="muted">{{ groups.length }} 项</span>
            <span class="spacer" />
            <span class="muted">{{ pages ? '相同页面的多个时段合并展示' : '选择网站查看网页明细' }}</span>
          </div>
          <div class="web-list inset" role="list" aria-label="时间排行">
            <div class="web-entry web-columns" aria-hidden="true">
              <span>{{ pages ? '网页标题 / 域名' : '网站域名 / 浏览器' }}</span><span
                >{{ metricNames[metric] }}占比</span
              ><span>{{ metricNames[metric] }}时长</span> <span>{{ metricNames[secondary] }}</span><span
                >片段</span
              ><span>最近使用</span>
            </div>
            <div v-for="(r, i) in groups.slice(0, limit)" :key="r.key" class="web-entry" role="listitem">
              <div class="row web-name">
                <span class="web-index">{{ pad(i + 1) }}</span>
                <div v-if="pages" class="web-page-name">
                  <strong class="ellipsis" :title="pageLabel(r)">{{ pageLabel(r) }}</strong>
                  <small class="ellipsis"
                    >{{ r.host }} ·
                    {{
                      Array.from(r.browsers)
                        .map((b) => browserNames[b])
                        .join(' / ')
                    }}<span v-if="r.showId" title="用于区分网页的本地短编号">
                      · #{{ r.pageId.slice(0, 6) }}</span
                    ></small
                  >
                </div>
                <button
                  v-else
                  class="flat web-domain"
                  :title="'查看 ' + r.host + ' 的网页明细'"
                  @click="drill(r.host)"
                >
                  <span class="row"
                    ><b class="ellipsis">{{ r.host }}</b
                    ><ChevronRight :size="14"
                  /></span>
                  <small
                    >{{
                      Array.from(r.browsers)
                        .map((b) => browserNames[b])
                        .join(' / ')
                    }}
                    · {{ r.identifiers.size ? r.identifiers.size + ' 个网页' : '仅域名' }}</small
                  >
                </button>
              </div>
              <div class="web-share">
                <div>
                  <i
                    v-if="r[metric] && summary[metric]"
                    :style="{ width: (100 * r[metric]) / summary[metric] + '%' }"
                  />
                </div>
                <span>{{ share(webSeconds(r, metric)) }}</span>
              </div>
              <b :title="'空闲 ' + duration(r.active + r.idle ? r.idle : null, true)">{{
                duration(webSeconds(r, metric), true)
              }}</b>
              <span>{{ duration(webSeconds(r, secondary), true) }}</span>
              <span>{{ r.segments }}</span>
              <span
                >{{ singleDay ? '' : monthDay(r.lastSeen - 1) + ' ' }}{{ clock(r.lastSeen - 1) }}</span
              >
            </div>
          </div>
          <button v-if="groups.length > limit" class="small" @click="limit += 50">
            再显示 {{ Math.min(50, groups.length - limit) }} 项
          </button>
          <p v-if="pages && !summary.pages" class="web-notice">
            <ShieldCheck />此范围只保存了域名，无法还原具体页面。开启网页明细后可查看新的网页记录。
          </p>
        </template>
        <div v-else class="empty web-empty">
          <History :size="23" />
          <strong>{{ all.length ? '没有符合条件的记录' : '所选日期还没有网站记录' }}</strong>
          <span v-if="all.length">请尝试其他关键词、日期或浏览器。</span>
          <span v-else-if="!live?.recording">继续记录后，在 Chrome 或 Edge 的普通窗口浏览网页。</span>
          <span v-else
            >在 Chrome 或 Edge 普通窗口浏览几秒后返回。编辑地址栏、隐私窗口和未识别的页面会跳过。</span
          >
        </div>
      </PanelBox>
      <p class="note web-footnote">
        只统计已识别的前台时段，已包含在浏览器应用时间内。片段指连续停留的一段时间。{{
          pages ? '普通查询参数和锚点不用于分组，部分页面可能合并。' : ''
        }}
      </p>
    </template>
    <div class="web-actions row wrap">
      <span class="muted">不保存完整网址 · 不同步到云端</span><span class="spacer" />
      <button
        v-if="data?.hasWeb"
        class="flat web-delete"
        :disabled="busy || welcome.preview"
        @click="erase"
      >
        <Trash2 />{{ host ? '清除此网站记录' : '清除全部网站记录' }}
      </button>
    </div>
    <WebOptions v-if="dialog" :initial="dialog" @close="dialog = undefined" />
  </div>
</template>
