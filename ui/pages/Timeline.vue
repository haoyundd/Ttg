<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { History, Search, ChevronLeft, ChevronRight } from 'lucide-vue-next'
import AppMark from '../components/AppMark.vue'
import PanelBox from '../components/PanelBox.vue'
import EmptyState from '../components/EmptyState.vue'
import { report, display, showApp } from '../session'
import { clock, duration, states, monthDay } from '../format'
import type { Presence } from '../models'
const filter = ref<Presence | ''>('')
const word = ref('')
const index = ref(0)
const size = 60
const items = computed(() =>
  (report.value?.timeline ?? [])
    .filter(
      (r) =>
        (!filter.value || r.state === filter.value) &&
        (display(r.app) + ' ' + r.app + ' ' + states[r.state])
          .toLowerCase()
          .includes(word.value.toLowerCase()),
    )
    .reverse(),
)
const visible = computed(() => items.value.slice(index.value * size, (index.value + 1) * size))
const count = computed(() => Math.ceil(items.value.length / size))
watch([filter, word], () => {
  index.value = 0
})
watch(count, (n) => (index.value = Math.max(0, Math.min(n - 1, index.value))))
</script>
<template>
  <PanelBox title="前台活动记录" caption="SESSION LOG" :icon="History">
    <template #tools
      ><span class="mono">{{ items.length }} 个片段</span></template
    >
    <div class="table-tools row">
      <label class="searchbox"
        ><Search /><input
          v-model="word"
          type="search"
          placeholder="搜索应用或状态"
          aria-label="搜索时间轴"
      /></label>
      <span class="spacer" />
      <select v-model="filter" aria-label="活动状态">
        <option value="">全部状态</option>
        <option v-for="(text, k) in states" :key="k" :value="k">{{ text }}</option>
      </select>
    </div>
    <div class="inset timeline">
      <button
        v-for="r in visible"
        :key="r.start"
        class="flat session"
        :disabled="!r.app || r.app.startsWith(':')"
        @click="showApp(r.app)"
      >
        <span class="mono"
          ><small>{{ monthDay(r.start) }}</small> {{ clock(r.start, true) }} –
          {{ clock(r.end, true) }}</span
        >
        <span class="pin" :class="r.state" />
        <span class="row"
          ><AppMark :app="r.app" /><strong class="ellipsis">{{
            display(r.app) || states[r.state]
          }}</strong></span
        >
        <span class="badge" :class="r.state">{{ states[r.state] }}</span>
        <span class="mono">{{ duration(r.end - r.start, true) }}</span>
      </button>
      <EmptyState
        v-if="!items.length"
        title="没有符合条件的片段"
        note="锁屏、暂停、休眠期间不累计使用时间"
      />
    </div>
    <div v-if="count > 1" class="pagination row">
      <span class="spacer" /><button
        class="square"
        aria-label="上一页"
        :disabled="!index"
        @click="index--"
      >
        <ChevronLeft /></button
      >{{ index + 1 }} / {{ count
      }}<button class="square" aria-label="下一页" :disabled="index >= count - 1" @click="index++">
        <ChevronRight />
      </button>
    </div>
  </PanelBox>
</template>
