<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight } from 'lucide-vue-next'
import { range, dateRange, custom, today, notify } from '../session'
import { shift } from '../format'
const labels = { today: '今天', yesterday: '昨天', week: '近 7 天', month: '近 30 天', custom: '自定义' }
const opened = ref(false)
const el = ref<HTMLElement>()
const start = ref('')
const end = ref('')
function outside(e: Event) {
  if (!el.value?.contains(e.target as Node)) opened.value = false
}
onMounted(() => document.addEventListener('pointerdown', outside))
onBeforeUnmount(() => document.removeEventListener('pointerdown', outside))
function choose(value: typeof range.value) {
  range.value = value
  opened.value = false
}
function toggle() {
  opened.value = !opened.value
  start.value = dateRange.value.first
  end.value = dateRange.value.last
}
function apply() {
  if (
    !start.value ||
    !end.value ||
    start.value > end.value ||
    end.value > today.value ||
    shift(start.value, 365) < end.value
  ) {
    notify('请选择有效日期，范围最多 366 天')
    return
  }
  custom.value = { first: start.value, last: end.value }
  range.value = 'custom'
  opened.value = false
}
function move(n: number) {
  const d = dateRange.value
  start.value = shift(d.first, n)
  end.value = shift(d.last, n)
  if (n === 1 && end.value > today.value) return
  if (start.value === end.value && end.value === today.value) range.value = 'today'
  else if (start.value === end.value && end.value === shift(today.value, -1)) range.value = 'yesterday'
  else apply()
}
</script>
<template>
  <div ref="el" class="range row" @keydown.esc="opened = false">
    <button class="square date-step" title="前一天" aria-label="前一天" @click="move(-1)">
      <ChevronLeft />
    </button>
    <button aria-label="选择日期" class="date-button" :aria-expanded="opened" @click="toggle">
      <CalendarDays />
      {{
        range === 'custom'
          ? dateRange.first === dateRange.last
            ? dateRange.first
            : dateRange.first.slice(5) + ' ~ ' + dateRange.last.slice(5)
          : labels[range]
      }}
      <ChevronDown :size="14" />
    </button>
    <button
      class="square date-step"
      title="后一天"
      aria-label="后一天"
      :disabled="dateRange.last >= today"
      @click="move(1)"
    >
      <ChevronRight />
    </button>
    <div v-if="opened" class="range-popup raised">
      <div class="two-grid">
        <button
          v-for="id in ['today', 'yesterday', 'week', 'month'] as const"
          :key="id"
          :class="{ selected: range === id }"
          @click="choose(id)"
        >
          {{ labels[id] }}
        </button>
      </div>
      <label>开始日期 <input v-model="start" type="date" :max="today" /></label
      ><label>结束日期 <input v-model="end" type="date" :max="today" /></label>
      <button class="primary full" @click="apply">应用日期范围</button>
    </div>
  </div>
</template>
