<script setup lang="ts">
import type { Component } from 'vue'
defineProps<{ title: string; caption?: string; icon?: Component }>()
</script>
<template>
  <section class="panel">
    <header class="panel-title">
      <component :is="icon" v-if="icon" :size="17" />
      <h2>{{ title }}</h2>
      <span v-if="caption" class="caption">{{ caption }}</span>
      <span class="spacer"></span>
      <slot name="tools"><i class="grip" aria-hidden="true" /></slot>
    </header>
    <div class="panel-body"><slot /></div>
  </section>
</template>
