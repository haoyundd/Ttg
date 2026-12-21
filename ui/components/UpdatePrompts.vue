<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ExternalLink, PackageCheck, ShieldCheck } from 'lucide-vue-next'
import { action, busy, error, live, prefs } from '../session'
import type { Release } from '../models'
import DialogBox from './DialogBox.vue'

const visible = ref(!document.hidden)
const choosing = ref(false)
const current = shallowRef<Release>()
let seen = ''

// 最小化或销毁窗口时不确认已读。重新显示后从后台保留的提醒继续。
function visibility() {
  visible.value = !document.hidden
}
onMounted(() => document.addEventListener('visibilitychange', visibility))
onBeforeUnmount(() => document.removeEventListener('visibilitychange', visibility))

// 不抢占网站授权、应用详情等已有对话框。每次可见状态变化和后台轮询均会再判断。
watch(
  [live, prefs, visible, busy],
  async () => {
    if (!visible.value || !prefs.value || !live.value || busy.value) return
    if (prefs.value.autoUpdates !== true) current.value = undefined
    if (choosing.value || current.value || document.querySelector('dialog[open]')) return
    if (prefs.value.autoUpdates === null) {
      choosing.value = true
      return
    }
    const next = live.value.updates.pending
    if (!prefs.value.autoUpdates || !next || next.version === seen) return
    current.value = next
    await nextTick()
    if (document.hidden || !document.querySelector('dialog.release-notice[open]')) {
      current.value = undefined
      return
    }
    seen = next.version
    try {
      await invoke('acknowledge_update', { version: next.version })
    } catch (e) {
      error.value = String(e)
    }
  },
  { immediate: true, flush: 'post' },
)

// 关闭或按 Esc 均视为暂不开启。失败时保留对话框让用户重试。
async function choose(enabled: boolean) {
  if (await action(() => invoke('choose_updates', { enabled }))) choosing.value = false
}

// 仅传递数字版本。外部浏览器由 Rust 打开，发布说明中的文字始终不可执行。
async function openVersion() {
  const version = current.value?.version
  if (version && (await action(() => invoke('open_version', { version })))) current.value = undefined
}
</script>

<template>
  <DialogBox
    v-if="choosing"
    title="要自动检查新版吗？"
    caption="UPDATES"
    class="update-choice"
    @close="choose(false)"
  >
    <div class="intro inset">
      <PackageCheck :size="44" />
      <div>
        <span class="caption">TTG / GITHUB RELEASES</span>
        <h2>有新版时，在窗口内提醒你</h2>
        <p>每 24 小时最多检查一次。GitHub 接口限流时会另查官方发布页。下载和安装由你决定。</p>
      </div>
    </div>
    <div class="privacy-line row">
      <ShieldCheck />不上传使用记录。可随时在设置中更改，或手动查看新版。
    </div>
    <div class="dialog-actions row">
      <span class="spacer" />
      <button :disabled="busy" @click="choose(false)">暂不开启</button>
      <button class="primary" :disabled="busy" @click="choose(true)">开启自动检查</button>
    </div>
  </DialogBox>
  <DialogBox
    v-else-if="current"
    :title="'发现新版 Ttg v' + current.version"
    caption="RELEASE"
    class="release-notice"
    @close="current = undefined"
  >
    <div class="release-notes inset" tabindex="0">
      {{ current.notes || '请在 GitHub 查看这个版本的更新说明。' }}
    </div>
    <p class="note">在 GitHub 下载后，从托盘退出 Ttg，再运行安装包。更新会保留本机记录。</p>
    <div class="dialog-actions row">
      <span class="spacer" />
      <button :disabled="busy" @click="current = undefined">知道了</button>
      <button class="primary" :disabled="busy" @click="openVersion"><ExternalLink />前往发布页</button>
    </div>
  </DialogBox>
</template>

<style scoped>
.release-notes {
  padding: 15px 18px;
  max-height: 40vh;
  overflow: auto;
  overflow-wrap: anywhere;
  background: var(--paper, #fffbef);
  white-space: pre-wrap;
  line-height: 1.8;
  user-select: text;
}
.intro svg {
  flex-shrink: 0;
  width: 40px;
  height: 40px;
  color: var(--forest);
}
</style>
