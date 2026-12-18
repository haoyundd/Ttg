<script setup lang="ts">
import { computed } from 'vue'
import { Clock3, Monitor, ArrowDownUp } from 'lucide-vue-next'
import { parts, percent, sum, hasTime, duration } from '../format'
import { report, total, hasDevice, go, range } from '../session'
const props = defineProps<{ kind: 'screen' | 'active' | 'traffic' }>()
const net = computed(() => props.kind === 'traffic')
const title = computed(
  () =>
    ({
      screen: '屏幕使用',
      active: '活跃时间',
      traffic: range.value === 'today' ? '今日流量' : '整机流量',
    })[props.kind],
)
const icon = computed(() => ({ screen: Monitor, active: Clock3, traffic: ArrowDownUp })[props.kind])
const value = computed(() => {
  const v = total.value
  if (!v) return null
  return props.kind === 'traffic'
    ? hasDevice.value
      ? sum(v.net.bytes)
      : null
    : hasTime(v, props.kind)
      ? v[props.kind]
      : null
})
const bars = computed(() => {
  const slots = report.value?.slots ?? []
  const v = slots.map((s) => (props.kind === 'traffic' ? sum(s.net.bytes) : s[props.kind]))
  const step = Math.max(1, Math.ceil(v.length / 24)),
    out = []
  for (let i = 0; i < v.length; i += step) out.push(v.slice(i, i + step).reduce((a, b) => a + b, 0))
  const max = Math.max(1, ...out)
  return out.map((n) => Math.round((n / max) * 100))
})
</script>
<template>
  <button
    class="metric raised"
    :class="kind"
    @click="go(net ? 'network' : kind === 'active' ? 'apps' : 'timeline')"
  >
    <span class="metric-title"
      ><component :is="icon" :size="18" /> {{ title }} <i class="spacer" /><i class="grip"
    /></span>
    <span class="metric-content">
      <span v-if="value === null" class="digits">—</span>
      <span v-else-if="net" class="digits"
        >{{ parts(value)[0] }}<small>{{ parts(value)[1] }}</small></span
      >
      <span v-else-if="value >= 3600" class="digits"
        >{{ Math.floor(value / 3600) }}<small>时</small>{{ Math.floor(value / 60) % 60
        }}<small>分</small></span
      >
      <span v-else class="digits"
        >{{ Math.floor(value / 60) }}<small>分</small>{{ value % 60 }}<small>秒</small></span
      >
      <span class="microbars" aria-hidden="true"
        ><i
          v-for="(n, i) in bars"
          :key="i"
          :style="{ height: Math.max(4, n) + '%', opacity: n ? 1 : 0.25 }"
      /></span>
    </span>
    <span class="metric-foot">
      <template v-if="kind === 'screen' && total?.unknown"
        >屏幕状态缺测 {{ duration(total.unknown) }}</template
      >
      <template v-else-if="kind === 'active' && total && total.screen > total.active + total.idle"
        >输入状态缺测 {{ duration(total.screen - total.active - total.idle) }}</template
      >
      <template v-else-if="value === null">暂无有效采样</template>
      <template v-else-if="kind === 'active'"
        >占屏幕时间 {{ percent(value, total?.screen ?? 0) }}%</template
      >
      <template v-else-if="kind === 'screen'">亮屏且已解锁</template>
      <template v-else>硬件网卡 · 上下行合计</template>
    </span>
  </button>
</template>
