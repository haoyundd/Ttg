<script setup lang="ts">
import { PanelsTopLeft, Download } from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import AppTable from '../components/AppTable.vue'
import { saveFile, busy } from '../session'
</script>
<template>
  <PanelBox title="应用明细" caption="APPLICATION LOG" :icon="PanelsTopLeft">
    <template #tools
      ><button class="small" :disabled="busy" @click="saveFile()"><Download />导出 CSV</button></template
    >
    <AppTable />
  </PanelBox>
</template>
