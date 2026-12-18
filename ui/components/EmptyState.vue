<script setup lang="ts">
import { Inbox } from 'lucide-vue-next'
defineProps<{ title: string; note?: string }>()
</script>
<template>
  <div class="empty">
    <Inbox :size="23" /><strong>{{ title }}</strong
    ><span v-if="note">{{ note }}</span
    ><slot />
  </div>
</template>
