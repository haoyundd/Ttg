<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref, watch } from 'vue'
import { init, use, type EChartsType } from 'echarts/core'
import { BarChart } from 'echarts/charts'
import { GridComponent, TooltipComponent } from 'echarts/components'
import { SVGRenderer } from 'echarts/renderers'
import type { Slot, Channel } from '../models'
import { bytes, clock, duration, monthDay } from '../format'
import { singleDay } from '../session'
use([BarChart, GridComponent, TooltipComponent, SVGRenderer])
const props = defineProps<{ slots: Slot[]; kind: 'time' | 'traffic'; channel?: Channel }>()
const root = ref<HTMLDivElement>()
let chart: EChartsType | undefined
let observer: ResizeObserver | undefined
// 按自然小时或自然日绘制，数据缺口不补零。时长和流量都从 Rust 传入的同一份统计中取值。
function draw() {
  if (!chart) return
  const time = props.kind === 'time'
  const channel = props.channel
  const rows = props.slots
  const labels = rows.map((s) => (singleDay.value ? clock(s.at) : monthDay(s.at)))
  const series = (name: string, color: string, f: (s: Slot) => number | null) => ({
    name,
    type: 'bar',
    stack: 'track',
    data: rows.map(f),
    barMaxWidth: 26,
    itemStyle: { color, borderColor: '#655d48', borderWidth: 0.65 },
    emphasis: { itemStyle: { borderWidth: 1.5, borderColor: '#322E24' } },
  })
  const amount = (s: Slot, d: 'rx' | 'tx') => {
    if (channel) return s.net.perapp || s.traffic[channel][d] ? s.traffic[channel][d] : null
    return s.net.device ? s.net.bytes[d] : null
  }
  const tick = (n: number) =>
    time
      ? n >= 3600
        ? Number((n / 3600).toFixed(1)) + ' h'
        : Math.round(n / 60) + ' 分'
      : bytes(n).replace(/\.0+(?= )/, '')
  const maximum = time ? Math.max(0, ...rows.map((s) => s.screen)) : 0
  chart.setOption(
    {
      animation: false,
      textStyle: {
        fontFamily: 'Consolas, Microsoft YaHei UI, monospace',
        fontSize: 11,
        color: '#584e3a',
      },
      grid: { top: 14, bottom: 26, left: time ? 48 : 75, right: 12 },
      xAxis: {
        type: 'category',
        data: labels,
        axisLabel: {
          fontSize: 11,
          interval: Math.max(
            0,
            Math.ceil(rows.length / Math.max(4, Math.floor((root.value?.clientWidth ?? 600) / 60))) - 1,
          ),
          hideOverlap: true,
          color: '#655b48',
        },
        axisTick: { show: false },
        axisLine: { lineStyle: { color: '#8a806b' } },
      },
      yAxis: {
        type: 'value',
        min: 0,
        max: time && singleDay.value ? 3600 : maximum === 0 && time ? 3600 : undefined,
        interval: time && singleDay.value ? 900 : undefined,
        splitNumber: 4,
        axisLabel: { fontSize: 11, formatter: tick, color: '#655b48' },
        splitLine: { lineStyle: { color: '#b6ac95', type: 'dashed', opacity: 0.7 } },
      },
      tooltip: {
        trigger: 'axis',
        confine: true,
        renderMode: 'richText',
        axisPointer: { type: 'shadow' },
        backgroundColor: '#fff9e7',
        borderRadius: 0,
        borderWidth: 1,
        borderColor: '#6b624f',
        textStyle: { fontSize: 12, color: '#312e26' },
        valueFormatter: (n: unknown) => (typeof n !== 'number' ? '—' : time ? duration(n) : bytes(n)),
      },
      series: time
        ? [
            series('活跃', '#72c996', (s) => (s.net.observed || s.screen ? s.active : null)),
            series('空闲', '#ffba72', (s) => (s.net.observed || s.screen ? s.idle : null)),
            series('输入未知', '#cabf9f', (s) =>
              s.net.observed || s.screen ? Math.max(0, s.screen - s.active - s.idle) : null,
            ),
          ]
        : [
            series('下载', '#72c996', (s) => amount(s, 'rx')),
            series('上传', '#ffb674', (s) => amount(s, 'tx')),
          ],
    },
    { notMerge: true },
  )
}
onMounted(() => {
  if (!root.value) return
  chart = init(root.value, undefined, { renderer: 'svg' })
  draw()
  observer = new ResizeObserver(() => {
    chart?.resize()
    draw()
  })
  observer.observe(root.value)
})
watch(() => [props.slots, props.kind, props.channel], draw)
onBeforeUnmount(() => {
  observer?.disconnect()
  chart?.dispose()
  chart = undefined
})
</script>
<template>
  <div
    ref="root"
    class="chart"
    role="img"
    :aria-label="kind === 'time' ? '使用时间柱状图' : '上下行流量柱状图'"
  />
</template>
