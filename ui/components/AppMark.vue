<script setup lang="ts">
import { computed } from 'vue'
import { EyeOff, Cpu, CircleHelp, AppWindow } from 'lucide-vue-next'
import { data, display } from '../session'
const props = defineProps<{ app: string }>()
const hue = computed(() => Array.from(props.app).reduce((h, v) => (h * 31 + v.charCodeAt(0)) % 359, 9))
</script>
<template>
  <span class="mark" aria-hidden="true" :style="{ '--hue': hue }">
    <img v-if="data?.icons[app]" :src="data.icons[app]" alt="" />
    <EyeOff v-else-if="app === ':private'" :size="16" />
    <Cpu v-else-if="app === ':system'" :size="16" />
    <CircleHelp v-else-if="app === ':unknown'" :size="16" />
    <AppWindow v-else-if="!app" :size="16" />
    <template v-else>{{ display(app).slice(0, 1).toUpperCase() }}</template>
  </span>
</template>
