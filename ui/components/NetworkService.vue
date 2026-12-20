<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { RefreshCw, ShieldCheck, Wrench } from 'lucide-vue-next'
import { action, busy, live, prefs, welcome } from '../session'
import type { NetworkServiceStatus } from '../models'

// 流量页没有设置草稿。显式传入 null，避免 Vue 把缺省布尔属性转换为 false。
const props = defineProps<{ draftEnabled: boolean | null }>()
const compact = computed(() => props.draftEnabled == null)
const state = ref<NetworkServiceStatus>()
const checking = ref(false)
const installing = ref(false)
const messages: Record<NetworkServiceStatus, string> = {
  missing: '未安装 TtgNetwork。主程序可以留在当前磁盘。',
  stopped: '服务已停止。修复后会重新启动服务。',
  disabled: '服务已被停用。修复会恢复自动启动并启动服务。',
  damaged: '服务文件缺失或与当前版本不匹配。修复会恢复配套文件。',
  running: '服务已启动',
  conflict: '同名服务的路径或身份异常。为保护系统，Ttg 不会修改它。请联系管理员核对 TtgNetwork。',
  restricted: '当前账户无法查询服务，请联系管理员检查服务查询权限。',
  unverified: '无法核对本机安装组件。请从安装目录启动 Ttg，或使用同版本的完整安装包覆盖修复。',
}
const changed = computed(() => props.draftEnabled != null && props.draftEnabled !== prefs.value?.network)
const ready = computed(() => state.value === 'running' && live.value?.network !== 'offline')
const canRepair = computed(
  () => state.value && ['missing', 'stopped', 'disabled', 'damaged', 'running'].includes(state.value),
)
const label = computed(() => (state.value === 'missing' ? '安装网络服务' : '修复网络服务'))

// 检查不请求管理员权限。采集恢复后丢弃旧诊断结果，避免把已经连接的服务再次显示为缺失。
let revision = 0
async function inspect() {
  if (welcome.value.preview || !prefs.value?.started) return
  const seq = ++revision
  checking.value = true
  try {
    const current = await invoke<NetworkServiceStatus>('network_service_status')
    if (seq === revision) state.value = current
  } catch {
    if (seq === revision) state.value = 'restricted'
  } finally {
    if (seq === revision) checking.value = false
  }
}
watch(
  () => live.value?.network,
  (next, prior) => {
    if (next === 'live') {
      revision++
      state.value = 'running'
      checking.value = false
    } else if (prior == null || next === 'offline' || prior === 'live') {
      void inspect()
    }
  },
  { immediate: true },
)

// 点击后才向固定的 Rust 入口请求安装。用户取消 UAC 时，保留未提交的设置和原采集状态。
async function repair() {
  if (busy.value || installing.value || !canRepair.value || changed.value) return
  installing.value = true
  try {
    await action(() => invoke('repair_network_service'), '网络服务已启动')
    await inspect()
  } finally {
    installing.value = false
  }
}
</script>
<template>
  <div
    v-if="!welcome.preview"
    class="network-service"
    :class="{ healthy: ready, compact, inset: !compact }"
    aria-live="polite"
  >
    <div v-if="!compact" class="row wrap">
      <ShieldCheck :size="16" />
      <strong>网络服务</strong>
      <span v-if="ready" class="service-ok">{{ messages.running }}</span>
      <span class="spacer"></span>
      <button type="button" class="small" :disabled="busy || checking || installing" @click="inspect">
        <RefreshCw />刷新状态
      </button>
    </div>
    <p v-if="installing">请确认 Windows 管理员提示，正在等待服务启动…</p>
    <p v-else-if="!state">正在检查本机网络组件…</p>
    <template v-else-if="!ready">
      <p>
        {{ state === 'running' ? live?.networkError || '服务已启动，等待桌面端连接。' : messages[state] }}
      </p>
      <template v-if="canRepair">
        <p>需要管理员确认。服务随 Windows 启动，仅在 Ttg 开启记录和分应用采集时统计。</p>
        <div class="row wrap service-action">
          <button
            type="button"
            class="primary small"
            :disabled="busy || checking || changed"
            @click="repair"
          >
            <Wrench />{{ label }}
          </button>
          <small v-if="changed">请先保存或撤销采集开关的修改。</small>
          <small v-else-if="!prefs?.network || prefs.paused">操作后仍保留当前采集设置。</small>
        </div>
      </template>
    </template>
  </div>
</template>
