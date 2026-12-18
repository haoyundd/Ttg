<script setup lang="ts">
import { computed } from 'vue'
import { ChevronRight, PanelsTopLeft, ArrowDownUp } from 'lucide-vue-next'
import PanelBox from './PanelBox.vue'
import AppMark from './AppMark.vue'
import EmptyState from './EmptyState.vue'
import { duration, sum, bytes } from '../format'
import { rows, sortedTime, go, showApp, hasApps, live } from '../session'
import type { Row } from '../models'
const props = defineProps<{ network?: boolean }>()
const amount = (item: Row) => (props.network ? sum(item.value.traffic.direct) : item.value.screen)
const items = computed(() =>
  (props.network
    ? rows.value.filter((r) => amount(r) > 0).sort((a, b) => amount(b) - amount(a))
    : sortedTime.value
  ).slice(0, 5),
)
</script>
<template>
  <PanelBox
    :title="network ? '应用流量排行' : '应用使用排行'"
    :caption="network ? 'TRAFFIC' : 'USAGE'"
    :icon="network ? ArrowDownUp : PanelsTopLeft"
    class="ranking"
  >
    <template #tools
      ><button class="flat link" @click="go(network ? 'network' : 'apps')">
        全部 <ChevronRight :size="14" /></button
    ></template>
    <div v-if="items.length" class="rank-list inset">
      <button
        v-for="(item, i) in items"
        :key="item.key"
        class="rank flat"
        :disabled="item.key.startsWith(':')"
        @click="showApp(item.key)"
      >
        <span class="serial">0{{ i + 1 }}</span>
        <AppMark :app="item.key" /><span class="ellipsis name">{{ item.name }}</span>
        <span class="meter" :class="{ orange: network }"
          ><i :style="{ width: Math.max(1, (amount(item) / amount(items[0])) * 100) + '%' }"
        /></span>
        <span class="mono amount">{{ network ? bytes(amount(item)) : duration(amount(item)) }}</span>
      </button>
    </div>
    <EmptyState
      v-else-if="network && !hasApps"
      title="暂无分应用流量"
      :note="live?.network === 'offline' ? '整机流量可独立统计' : '当前日期没有有效采样'"
      ><button class="link flat" @click="go('network')">查看采集状态 <ChevronRight /></button
    ></EmptyState>
    <EmptyState
      v-else
      :title="network ? '还没有应用网络收发' : '还没有应用使用记录'"
      note="可切换日期查看其他时间段"
    />
  </PanelBox>
</template>
