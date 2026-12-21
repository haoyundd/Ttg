<script setup lang="ts">
import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { CircleSlash, Globe, PanelsTopLeft, Check, ShieldCheck, TriangleAlert } from 'lucide-vue-next'
import { action, busy, prefs, error, welcome } from '../session'
import { webModes } from '../web'
import type { WebMode, WebSettings } from '../models'
import DialogBox from './DialogBox.vue'
const props = defineProps<{ initial?: WebMode }>()
const emit = defineEmits<{ close: [] }>()
const current = prefs.value!.web
const mode = ref(props.initial ?? current.mode)
const only = ref(current.onlyListed)
const activeOnly = ref(current.activeOnly)
const input = ref(current.domains.join('\n'))
const choices = [
  { mode: 'off', icon: CircleSlash, detail: '保留历史，停止识别' },
  { mode: 'sites', icon: Globe, detail: '只看每个网站的总时长' },
  { mode: 'pages', icon: PanelsTopLeft, detail: '区分同一网站下的页面' },
] as const
// 只处理用户明确输入的域名，完整网址由后台拒绝保存，不自动猜测范围。
const domains = computed(() => [
  ...new Set(
    input.value
      .toLowerCase()
      .split(/[\s,，;；]+/)
      .filter(Boolean),
  ),
])
const missing = computed(() => mode.value !== 'off' && only.value && !domains.value.length)
function close() {
  if (busy.value) return
  error.value = ''
  emit('close')
}
// 使用独立命令，避免临时对话框提交设置页中尚未保存的其他修改。
async function submit() {
  if (missing.value || welcome.value.preview) return
  const web: WebSettings = {
    mode: mode.value,
    activeOnly: activeOnly.value,
    onlyListed: only.value,
    domains: domains.value,
  }
  if (await action(() => invoke('configure_web', { web }), '网站设置已保存')) close()
}
</script>

<template>
  <DialogBox class="web-options" title="网站统计设置" caption="WEB PRIVACY" @close="close">
    <form @submit.prevent="submit">
      <h3>选择记录范围</h3>
      <div class="web-choices">
        <button
          v-for="c in choices"
          :key="c.mode"
          type="button"
          :aria-pressed="mode === c.mode"
          :class="{ selected: mode === c.mode }"
          @click="mode = c.mode"
        >
          <span><component :is="c.icon" />{{ webModes[c.mode] }}</span>
          <small>{{ c.detail }}</small>
        </button>
      </div>
      <div v-if="mode === 'pages'" class="web-notice caution">
        <TriangleAlert />
        <span
          >将保存域名、网页标题和本地页面标识。标题可能含搜索词、姓名或文档名。数据库备份也会包含这些记录。</span
        >
      </div>
      <div v-else class="web-notice">
        <ShieldCheck /><span>{{
          mode === 'off'
            ? '关闭后不再读取浏览器地址栏。此前的记录可以在网站页单独清除。'
            : '只保存域名、浏览器和前台时段，不保存网页标题或页面标识。'
        }}</span>
      </div>
      <template v-if="mode !== 'off'">
        <label class="web-active-only row">
          <input v-model="activeOnly" type="checkbox" name="active-only" />
          <span
            >只记录活跃时段
            <small
              >连续
              {{
                prefs?.idleMinutes
              }}
              分钟无操作或无法确认输入状态时，暂停读取网页。看视频或长时间阅读时建议关闭此项。</small
            >
          </span>
        </label>
        <div class="row web-list-head">
          <h3>网站名单</h3>
          <span class="spacer" />
          <div class="segmented">
            <button
              type="button"
              :aria-pressed="!only"
              :class="{ selected: !only }"
              @click="only = false"
            >
              排除这些网站
            </button>
            <button type="button" :aria-pressed="only" :class="{ selected: only }" @click="only = true">
              仅记录这些网站
            </button>
          </div>
        </div>
        <textarea
          v-model="input"
          rows="3"
          class="inset"
          aria-label="网站域名名单"
          autocomplete="off"
          spellcheck="false"
          placeholder="每行一个域名，例如 example.com"
        />
        <small v-if="missing" class="web-invalid" role="alert">请先填写至少一个域名。</small>
        <small v-else>同时匹配子域名。请勿填写网址、路径或端口。已填 {{ domains.length }} / 256</small>
      </template>
      <p class="note">
        只识别前台 Chrome 和 Edge
        的普通窗口。无痕、地址栏编辑中或无法识别的页面会跳过。设置仅对保存后的记录生效。
      </p>
      <div class="row dialog-actions">
        <span class="muted">仅保存在本机</span><span class="spacer" />
        <button type="button" :disabled="busy" @click="close">取消</button>
        <button type="submit" class="primary" :disabled="busy || missing || welcome.preview">
          <Check />保存网站设置
        </button>
      </div>
    </form>
  </DialogBox>
</template>
