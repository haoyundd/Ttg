<script setup lang="ts">
import { computed, ref } from 'vue'
import { ChartColumnBig, Download, ClipboardList, Tags } from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import TrendChart from '../components/TrendChart.vue'
import RankList from '../components/RankList.vue'
import EmptyState from '../components/EmptyState.vue'
import { dateRange, report, rows, total, data, singleDay, saveFile, busy, range } from '../session'
import { bytes, dateText, difference, duration, percent, sum } from '../format'
const kind = ref<'time' | 'traffic'>('time')
const categories = computed(() => {
  const groups = new Map<string, number>()
  for (const r of rows.value) {
    if (!r.value.screen) continue
    const name = r.category || '未分类'
    groups.set(name, (groups.get(name) ?? 0) + r.value.screen)
  }
  return [...groups.entries()].sort((a, b) => b[1] - a[1])
})
const title = computed(() =>
  singleDay.value
    ? '日报'
    : range.value === 'week'
      ? '近七天周报'
      : range.value === 'month'
        ? '近三十天月报'
        : '自定义报告',
)
const comparisons = computed(() => {
  const a = total.value,
    b = data.value?.previous
  if (!a || !b) return []
  const time = (text: string, k: 'screen' | 'active' | 'idle') => ({
    text,
    value: duration(a.net.observed || a.screen ? a[k] : null),
    change: b.net.observed && a.net.observed ? difference(a[k], b[k]) : '—',
  })
  return [
    time('屏幕使用', 'screen'),
    time('活跃时间', 'active'),
    time('空闲时间', 'idle'),
    {
      text: '整机流量',
      value: bytes(a.net.device ? sum(a.net.bytes) : null),
      change: b.net.device && a.net.device ? difference(sum(a.net.bytes), sum(b.net.bytes)) : '—',
    },
  ]
})
</script>
<template>
  <div class="stack">
    <PanelBox
      :title="title"
      :caption="dateText(dateRange.first) + (singleDay ? '' : ' — ' + dateText(dateRange.last))"
      :icon="ClipboardList"
    >
      <template #tools
        ><button class="small primary" :disabled="busy" @click="saveFile()">
          <Download /> 导出 CSV
        </button></template
      >
      <div class="comparison inset">
        <div v-for="item in comparisons" :key="item.text">
          <span>{{ item.text }}</span><strong class="mono">{{ item.value }}</strong
          ><small>较上期 {{ item.change }}</small>
        </div>
      </div>
      <p class="note">与此前相同天数对比，未采集的时段不补算。整机流量按物理网卡统计。</p>
    </PanelBox>
    <PanelBox title="变化趋势" caption="TRENDS" :icon="ChartColumnBig">
      <template #tools
        ><div class="segmented">
          <button :class="{ selected: kind === 'time' }" @click="kind = 'time'">使用时间</button
          ><button :class="{ selected: kind === 'traffic' }" @click="kind = 'traffic'">网络流量</button>
        </div></template
      >
      <div class="inset graph report-chart">
        <TrendChart v-if="report" :slots="report.slots" :kind="kind" />
      </div>
    </PanelBox>
    <div class="two-grid">
      <PanelBox title="分类用时" caption="CATEGORIES" :icon="Tags">
        <div v-if="categories.length" class="inset category-list">
          <div v-for="[label, seconds] in categories" :key="label" class="row">
            <strong class="ellipsis">{{ label }}</strong>
            <span class="meter"><i :style="{ width: percent(seconds, total?.screen ?? 0) + '%' }" /></span
            ><span class="mono">{{ duration(seconds) }}</span>
          </div>
        </div>
        <EmptyState v-else title="暂无分类数据" note="在应用详情中添加分类" />
      </PanelBox>
      <RankList />
    </div>
  </div>
</template>
