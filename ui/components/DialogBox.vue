<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { X } from 'lucide-vue-next'
import { error, busy } from '../session'
defineProps<{ title: string; caption?: string; fixed?: boolean }>()
const emit = defineEmits<{ close: [] }>()
const box = ref<HTMLDialogElement>()
onMounted(() => box.value?.showModal())
onBeforeUnmount(() => box.value?.close())
</script>
<template>
  <dialog ref="box" class="dialog" :aria-label="title" @cancel.prevent="!fixed && !busy && emit('close')">
    <div class="dialog-title">
      <img src="/ttg.svg" width="23" height="23" alt="" />
      <strong>{{ title }}</strong><span class="caption">{{ caption }}</span
      ><span class="spacer" />
      <button
        v-if="!fixed"
        class="square"
        aria-label="关闭对话框"
        :disabled="busy"
        @click="emit('close')"
      >
        <X :size="16" />
      </button>
    </div>
    <div class="dialog-content">
      <div v-if="error" class="warning" role="alert">
        {{ error }} <button @click="error = ''">关闭</button>
      </div>
      <slot />
    </div>
  </dialog>
</template>
