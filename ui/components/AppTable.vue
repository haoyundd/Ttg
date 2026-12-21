<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  Search,
  ChevronLeft,
  ChevronRight,
  ArrowDownWideNarrow,
  SlidersHorizontal,
  Settings2,
} from 'lucide-vue-next'
import { bytes, duration, sum } from '../format'
import { rows, live, showApp, search, hasApps, includesToday, display } from '../session'
import type { Channel, Row } from '../models'
import AppMark from './AppMark.vue'
import EmptyState from './EmptyState.vue'
const props = defineProps<{ network?: boolean; channel?: Channel }>()
const filter = ref('')
const category = ref('')
const order = ref(props.network ? 'sum' : 'screen')
const index = ref(0)
const channel = computed(() => props.channel ?? 'direct')
const word = computed({
  get: () => (props.network ? filter.value : search.value),
  set: (v) => {
    if (props.network) filter.value = v
    else search.value = v
  },
})
const categories = computed(() => [...new Set(rows.value.map((r) => r.category).filter(Boolean))])
const menu = ref<{ x: number; y: number; key: string }>()
const size = 40
const all = computed(() => {
  const output = rows.value.slice()
  if (!props.network || !includesToday.value) return output
  const seen = new Set(output.map((r) => r.key))
  // 刚收到的实时采样可能早于下一次报表刷新，让新进程也能出现在实时排行。
  for (const key of Object.keys(live.value?.apps ?? {})) {
    if (seen.has(key)) continue
    const zero = { direct: { rx: 0, tx: 0 }, proxy: { rx: 0, tx: 0 } }
    output.push({
      key,
      name: display(key),
      category: '',
      value: {
        screen: 0,
        active: 0,
        idle: 0,
        unknown: 0,
        net: { bytes: { rx: 0, tx: 0 }, observed: 0, device: 0, perapp: 0, lost: 0 },
        traffic: zero,
        contexts: [zero, zero, zero, zero],
      },
    })
  }
  return output
})
const channelBytes = (r: Row) => r.value.traffic[channel.value]
const appRate = (key: string) =>
  live.value?.network === 'live' && live.value.appRateSeconds > 0 && includesToday.value
    ? (live.value.apps[key]?.[channel.value] ?? { rx: 0, tx: 0 })
    : null
const score = (row: Row) => {
  const v = row.value
  switch (order.value) {
    case 'screen':
      return v.screen
    case 'active':
      return v.active
    case 'idle':
      return v.idle
    case 'rx':
      return channelBytes(row).rx
    case 'tx':
      return channelBytes(row).tx
    case 'background':
      return sum(v.contexts[1][channel.value])
    case 'rate':
      return sum(appRate(row.key) ?? { rx: 0, tx: 0 })
    default:
      return sum(channelBytes(row))
  }
}
const filtered = computed(() =>
  all.value
    .filter((r) => {
      if (category.value && r.category !== category.value) return false
      if (props.network && sum(channelBytes(r)) === 0 && sum(appRate(r.key) ?? { rx: 0, tx: 0 }) === 0)
        return false
      return [r.name, r.key, r.category].join(' ').toLowerCase().includes(word.value.toLowerCase().trim())
    })
    .sort((a, b) => score(b) - score(a) || a.name.localeCompare(b.name, 'zh-CN')),
)
const count = computed(() => Math.ceil(filtered.value.length / size))
const visible = computed(() => filtered.value.slice(index.value * size, (index.value + 1) * size))
watch([category, word, order, channel], () => {
  index.value = 0
})
watch(count, (n) => (index.value = Math.max(0, Math.min(n - 1, index.value))))
function context(e: MouseEvent, key: string) {
  if (key.startsWith(':')) return
  menu.value = {
    x: Math.min(e.clientX, window.innerWidth - 185),
    y: Math.min(e.clientY, window.innerHeight - 70),
    key,
  }
}
</script>
<template>
  <div class="table-tools row">
    <label class="searchbox"
      ><Search :size="16" /><input
        id="app-search"
        v-model="word"
        type="search"
        placeholder="搜索应用、进程或分类"
        aria-label="搜索应用、进程或分类"
    /></label>
    <label v-if="!network" class="inline-field"
      ><SlidersHorizontal /><select v-model="category" aria-label="按分类筛选">
        <option value="">全部分类</option>
        <option v-for="item in categories" :key="item">{{ item }}</option>
      </select></label
    >
    <span class="spacer" />
    <label class="inline-field"
      ><ArrowDownWideNarrow /><select v-model="order" aria-label="排序方式">
        <template v-if="!network"
          ><option value="screen">使用时间</option>
          <option value="active">活跃时间</option>
          <option value="idle">空闲时间</option></template
        >
        <option value="sum">网络用量</option>
        <template v-if="network"
          ><option value="rx">下载量</option>
          <option value="tx">上传量</option>
          <option value="background">后台用量</option>
          <option v-if="includesToday" value="rate">当前网速</option></template
        >
      </select></label
    >
  </div>
  <div class="table-wrap inset">
    <table v-if="visible.length" :class="{ traffic: network }">
      <thead>
        <tr>
          <th>应用名称</th>
          <template v-if="network"
            ><th v-if="includesToday" title="按事件时间计算下载和上传均速，预留 2 秒接收延迟">
              {{ live?.appRateSeconds ? live.appRateSeconds + ' 秒均速' : '下载 / 上传' }}
              <span v-if="live?.appRateSeconds"> ↓ / ↑</span>
            </th>
            <th>下载</th>
            <th>上传</th>
            <th>后台</th>
            <th>离开时</th>
            <th>合计</th></template
          >
          <template v-else
            ><th>分类</th>
            <th>使用时间</th>
            <th>活跃</th>
            <th>空闲</th>
            <th>网络用量</th></template
          >
          <th aria-label="操作" />
        </tr>
      </thead>
      <tbody>
        <tr
          v-for="r in visible"
          :key="r.key"
          :class="{ interactive: !r.key.startsWith(':') }"
          @click="showApp(r.key)"
          @contextmenu.prevent="context($event, r.key)"
        >
          <td>
            <span class="row identity"
              ><AppMark :app="r.key" /><span class="ellipsis"
                ><b>{{ r.name }}</b
                ><small v-if="!r.key.startsWith(':')">{{ r.key }}.exe</small></span
              ></span
            >
          </td>
          <template v-if="network">
            <td v-if="includesToday">
              <span class="speed-pair"
                >{{ bytes(appRate(r.key)?.rx, true) }}<br />{{ bytes(appRate(r.key)?.tx, true) }}</span
              >
            </td>
            <template v-if="!sum(channelBytes(r))"
              ><td v-for="n in 5" :key="n" title="等待累计用量刷新">—</td></template
            >
            <template v-else
              ><td>{{ bytes(channelBytes(r).rx) }}</td>
              <td>{{ bytes(channelBytes(r).tx) }}</td>
              <td>{{ bytes(sum(r.value.contexts[1][channel])) }}</td>
              <td>{{ bytes(sum(r.value.contexts[2][channel])) }}</td>
              <td>
                <strong>{{ bytes(sum(channelBytes(r))) }}</strong>
              </td></template
            >
          </template>
          <template v-else>
            <td>
              <span v-if="r.category" class="badge">{{ r.category }}</span><span v-else class="muted"
                >未分类</span
              >
            </td>
            <td>
              <strong>{{ duration(r.value.screen) }}</strong>
            </td>
            <td>{{ duration(r.value.active) }}</td>
            <td>{{ duration(r.value.idle) }}</td>
            <td>{{ bytes(hasApps ? sum(r.value.traffic.direct) : null) }}</td>
          </template>
          <td>
            <button
              v-if="!r.key.startsWith(':')"
              class="square flat link"
              :aria-label="'查看 ' + r.name + ' 详情'"
              @click.stop="showApp(r.key)"
            >
              <ChevronRight />
            </button>
          </td>
        </tr>
      </tbody>
    </table>
    <EmptyState
      v-else
      :title="
        word || category
          ? '没有符合条件的应用'
          : network && !hasApps
            ? '所选时段缺少分应用采集数据'
            : network
              ? '这段时间没有对应流量'
              : '这段时间还没有应用记录'
      "
      :note="
        word
          ? '请尝试其他关键词'
          : network && !hasApps
            ? '缺测不代表流量为零，请检查网络服务或切换日期。'
            : '可切换日期查看其他时间段'
      "
    />
  </div>
  <div class="pagination row">
    <span>共 {{ filtered.length }} 个应用</span><span class="spacer" /><template v-if="count > 1">
      <button class="square" aria-label="上一页" :disabled="!index" @click="index--">
        <ChevronLeft /></button
      >{{ index + 1 }} / {{ count }}
      <button class="square" aria-label="下一页" :disabled="index >= count - 1" @click="index++">
        <ChevronRight /></button
    ></template>
  </div>
  <div
    v-if="menu"
    class="context-layer"
    @click="menu = undefined"
    @contextmenu.prevent="menu = undefined"
    @keydown.esc="menu = undefined"
  >
    <button
      class="context"
      :style="{ top: menu.y + 'px', left: menu.x + 'px' }"
      @click="showApp(menu.key)"
    >
      <Settings2 /> 详情与应用规则
    </button>
  </div>
</template>
