<script setup lang="ts">
import { ChartColumnBig } from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import TrendChart from '../components/TrendChart.vue'
import SpeedMonitor from '../components/SpeedMonitor.vue'
import RankList from '../components/RankList.vue'
import MetricCard from '../components/MetricCard.vue'
import { report, singleDay } from '../session'
</script>
<template>
  <div class="overview stack">
    <div class="metrics">
      <MetricCard kind="screen" /><MetricCard kind="active" /><MetricCard kind="traffic" />
    </div>
    <div class="chart-row">
      <PanelBox
        :title="singleDay ? '分时使用趋势' : '每日使用趋势'"
        caption="ACTIVITY"
        :icon="ChartColumnBig"
      >
        <template #tools
          ><span class="legend"><i />活跃 <i class="orange" />空闲</span></template
        >
        <div class="inset graph"><TrendChart v-if="report" :slots="report.slots" kind="time" /></div>
      </PanelBox>
      <SpeedMonitor />
    </div>
    <div class="two-grid"><RankList /><RankList network /></div>
  </div>
</template>
