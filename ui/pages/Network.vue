<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  ArrowDownUp,
  ChartColumnBig,
  RefreshCw,
  Settings2,
  ShieldCheck,
  Gauge,
  ArrowDown,
  ArrowUp,
} from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import AppTable from '../components/AppTable.vue'
import SpeedMonitor from '../components/SpeedMonitor.vue'
import NetworkService from '../components/NetworkService.vue'
import TrendChart from '../components/TrendChart.vue'
import { bytes, duration, percent, sum } from '../format'
import {
  live,
  data,
  total,
  report,
  go,
  retry,
  networkText,
  display,
  showApp,
  busy,
  includesToday,
} from '../session'
import type { Channel } from '../models'
const channel = ref<Channel>('direct')
const budgets = computed(() => data.value?.budgets.filter((x) => x.channel !== 'screen') ?? [])
const coverage = computed(() => total.value?.net)
// 少一秒也不显示完整覆盖。极小比例保留方向，避免用户把未知或局部缺测当成零。
function ratio(part: number, whole: number) {
  if (!whole) return '—'
  if (!part) return '0%'
  if (part === whole) return '100%'
  const tenth = Math.floor((part / whole) * 1000)
  return tenth ? tenth / 10 + '%' : '<0.1%'
}

// 两个通道单独计算。隐藏应用仍有归属，不和进程无法识别的字节合并。
const attribution = computed(() => {
  const current = report.value
  if (!current) return null
  const all = sum(current.total.traffic[channel.value])
  const unknown = current.apps[':unknown']
  const unassigned = unknown ? sum(unknown.traffic[channel.value]) : 0
  return all ? { all, unassigned } : null
})
</script>
<template>
  <div class="stack network-page">
    <div class="chart-row">
      <PanelBox title="整机流量" caption="ADAPTERS" :icon="ChartColumnBig">
        <template #tools
          ><strong class="mono">{{
            bytes(coverage?.device ? sum(coverage.bytes) : null)
          }}</strong></template
        >
        <div class="inset graph">
          <div class="row chart-summary">
            <span
              ><ArrowDown :size="15" />下载 {{ bytes(coverage?.device ? coverage.bytes.rx : null) }}</span
            ><span
              ><ArrowUp :size="15" />上传 {{ bytes(coverage?.device ? coverage.bytes.tx : null) }}</span
            >
          </div>
          <TrendChart v-if="report" :slots="report.slots" kind="traffic" />
        </div>
      </PanelBox>
      <SpeedMonitor />
    </div>
    <div
      class="status-strip raised row wrap"
      :class="{
        caution:
          live?.network === 'offline' ||
          coverage?.lost ||
          (coverage && coverage.device < coverage.observed),
      }"
    >
      <ShieldCheck /><strong>{{ networkText }}</strong>
      <template v-if="coverage?.observed">
        <span
          >网卡覆盖 {{ ratio(coverage.device, coverage.observed)
          }}<template v-if="coverage.device < coverage.observed">
            · 缺测 {{ duration(coverage.observed - coverage.device, true) }}</template
          ></span
        >
        <span
          >分应用覆盖 {{ ratio(coverage.perapp, coverage.observed)
          }}<template v-if="coverage.perapp < coverage.observed">
            · 缺测 {{ duration(coverage.observed - coverage.perapp, true) }}</template
          ></span
        >
        <span>丢失事件 {{ coverage.perapp || coverage.lost ? coverage.lost : '—' }}</span>
      </template>
      <span v-else>本时段无有效采样</span>
      <span class="spacer" />
      <button v-if="live?.network === 'offline'" class="small" :disabled="busy" @click="retry">
        <RefreshCw />重新连接
      </button>
      <button
        v-if="live?.network === 'disabled' || live?.network === 'offline'"
        class="small"
        @click="go('settings')"
      >
        <Settings2 />采集设置
      </button>
      <small v-if="live?.network === 'offline'" class="basis">
        整机统计继续运行，每 10 秒重试连接。缺测时段无法补回分应用明细。
      </small>
      <NetworkService v-if="live?.network === 'offline'" :draft-enabled="null" />
    </div>
    <PanelBox title="流量额度" caption="BUDGET" :icon="Gauge">
      <template #tools><button class="small" @click="go('settings')">调整额度</button></template>
      <p v-if="!budgets.length" class="note">
        当前未设置额度。可在设置中配置整机额度，也可点击应用设置单独提醒。
      </p>
      <div v-else class="budgets">
        <button
          v-for="b in budgets"
          :key="b.period + b.app + b.channel"
          class="flat budget"
          @click="b.app ? showApp(b.app) : go('settings')"
        >
          <span class="ellipsis"
            >{{ b.app ? display(b.app) : '整机' }} · {{ b.period.length === 7 ? '本月' : '今日'
            }}{{ b.channel === 'proxy' ? ' · 代理' : '' }}</span
          >
          <span class="meter" :class="{ orange: b.used / b.limit >= 0.8 }"
            ><i :style="{ width: Math.min(100, percent(b.used, b.limit)) + '%' }"
          /></span>
          <span class="mono">{{ bytes(b.available ? b.used : null) }} / {{ bytes(b.limit) }}</span>
        </button>
      </div>
    </PanelBox>
    <PanelBox title="分应用流量" caption="NETWORK LOG" :icon="ArrowDownUp">
      <template #tools
        ><div class="segmented">
          <button :class="{ selected: channel === 'direct' }" @click="channel = 'direct'">网络收发</button
          ><button :class="{ selected: channel === 'proxy' }" @click="channel = 'proxy'">本机代理</button>
        </div></template
      >
      <p class="note">
        <strong
          v-if="attribution?.unassigned"
          class="unassigned"
          title="无法确认进程的收发量，占当前通道已记录字节的比例"
        >
          未归属 {{ bytes(attribution.unassigned) }}（{{
            ratio(attribution.unassigned, attribution.all)
          }}）
        </strong>
        {{
          channel === 'direct'
            ? '含局域网和代理出口，整机额度仅按网卡计算。'
            : '仅统计应用与系统显式本机代理之间的收发，单列计量。'
        }}
        {{ live?.proxy ? '已检测到本机代理。' : '' }}VPN 和透明代理可能无法归属。
        <template v-if="includesToday && live?.network === 'live'">{{
          live.appRateSeconds ? '均速约延迟 2 秒。' : '正在等待完整测速样本。'
        }}</template>
      </p>
      <AppTable network :channel="channel" />
    </PanelBox>
  </div>
</template>
