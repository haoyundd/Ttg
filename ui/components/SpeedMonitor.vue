<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowUp, ArrowDown, Radio } from 'lucide-vue-next'
import { live, rate, recording } from '../session'
import { parts, bytes, clock } from '../format'
const cursor = ref<number>()
const samples = computed(() => {
  const history = live.value?.rates ?? []
  const end = history.at(-1)?.at ?? 0
  const map = new Map(history.map((x) => [x.at, x.bytes]))
  return Array.from({ length: 60 }, (_, i) => ({ at: end - 59 + i, bytes: map.get(end - 59 + i) }))
})
const point = computed(() => (cursor.value == null ? rate.value : samples.value[cursor.value]?.bytes))
const max = computed(() =>
  Math.max(1024, ...samples.value.flatMap((r) => [r.bytes?.rx ?? 0, r.bytes?.tx ?? 0])),
)
// 缺失的一秒单独断开折线，暂停后不保留旧速率。
function path(field: 'rx' | 'tx') {
  let d = '',
    start = true
  samples.value.forEach((s, i) => {
    if (!s.bytes) {
      start = true
      return
    }
    d += (start ? 'M' : 'L') + i * 10 + ' ' + (87 - (s.bytes[field] / max.value) * 78) + ' '
    start = false
  })
  return d
}
function hover(e: PointerEvent) {
  const box = (e.currentTarget as SVGElement).getBoundingClientRect()
  cursor.value = Math.max(0, Math.min(59, Math.round(((e.clientX - box.left) / box.width) * 59)))
}
</script>
<template>
  <div class="monitor inset">
    <div class="monitor-head">
      <Radio :size="16" /> 实时网速 <span class="spacer" /><span class="mono">{{
        cursor != null && samples[cursor]?.bytes ? clock(samples[cursor].at, true) : '最近 60 秒'
      }}</span>
    </div>
    <div class="readouts">
      <div v-for="field in ['rx', 'tx'] as const" :key="field" :class="field">
        <span
          ><ArrowDown v-if="field === 'rx'" :size="15" /><ArrowUp v-else :size="15" />{{
            field === 'rx' ? '下载' : '上传'
          }}</span
        >
        <strong
          >{{ parts(point?.[field])[0]
          }}<small>{{ parts(point?.[field])[1] }}{{ point ? '/s' : '' }}</small></strong
        >
      </div>
    </div>
    <div class="scope">
      <svg
        viewBox="0 0 590 94"
        preserveAspectRatio="none"
        role="img"
        aria-label="最近 60 秒上下行速率曲线"
        @pointermove="hover"
        @pointerleave="cursor = undefined"
      >
        <path
          v-for="(field, i) in ['rx', 'tx'] as const"
          :key="field"
          :d="path(field)"
          :stroke="i ? '#ffba72' : '#93e4a8'"
          fill="none"
          :stroke-width="i ? 1.5 : 2"
          vector-effect="non-scaling-stroke"
        />
        <line
          v-if="cursor != null"
          :x1="cursor * 10"
          :x2="cursor * 10"
          y1="0"
          y2="94"
          stroke="#fff4cf"
          stroke-dasharray="3 3"
        />
      </svg>
      <span v-if="!rate" class="scope-hint">{{ recording ? '等待网卡采样' : '已暂停' }}</span>
    </div>
    <div class="monitor-bottom">
      <span>−60 s</span><span>刻度 {{ bytes(max, true) }}</span
      ><span>现在</span>
    </div>
  </div>
</template>
