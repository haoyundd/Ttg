<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { ArrowRight, ArchiveRestore, Database, ShieldCheck } from 'lucide-vue-next'
import { prefs, cfg, busy, action, save, welcome, error } from '../session'
import DialogBox from '../components/DialogBox.vue'
async function adopt() {
  welcome.value.imported = await action(() => invoke('adopt_legacy'))
}
async function begin() {
  if (!prefs.value) return
  await save(
    { ...prefs.value, started: true, paused: false, network: welcome.value.network },
    cfg.value?.startupUnavailable ? null : welcome.value.autostart,
    welcome.value.autoUpdates,
  )
}
function preview() {
  error.value = ''
  welcome.value.preview = true
}
</script>
<template>
  <DialogBox title="欢迎使用 Ttg" caption="FIRST RUN" fixed class="welcome">
    <div class="intro inset">
      <img src="/ttg.svg" width="86" height="86" alt="" />
      <div>
        <span class="caption">TTG / ACTIVITY MONITOR</span>
        <h2>看看时间和流量都去了哪儿</h2>
        <p>在本机记录屏幕时间、前台应用和网络用量。</p>
      </div>
    </div>
    <div class="privacy-line row"><ShieldCheck />网站统计默认关闭。不会记录键盘内容和网络正文。</div>
    <label class="control"
      ><span
        >登录 Windows 后自动启动<small>{{
          cfg?.startupUnavailable
            ? '系统限制读取启动项，本次跳过自动启动。'
            : cfg?.startupBlocked && welcome.autostart
              ? '请在任务管理器的启动应用中启用 Ttg。'
              : '静默进入托盘，保留上次的暂停状态。'
        }}</small></span
      ><input v-if="!cfg?.startupUnavailable" v-model="welcome.autostart" type="checkbox"
    /></label>
    <label class="control"
      ><span>统计分应用流量<small>需安装可选网络服务。服务不可用时仍可统计整机流量。</small></span
      ><input v-model="welcome.network" type="checkbox"
    /></label>
    <label class="control">
      <span>自动检查新版<small>每天最多访问一次 GitHub，不上传统计数据。新版由你手动安装。</small></span>
      <input v-model="welcome.autoUpdates" type="checkbox" />
    </label>
    <div v-if="cfg?.canImport" class="legacy row">
      <ArchiveRestore /><span
        >发现旧版记录 · 0.1.x<small>可在开始前导入一次，原库保持不变。请先退出旧版。</small></span
      ><span class="spacer" /><button :disabled="busy" @click="adopt">导入旧记录</button>
    </div>
    <div v-else-if="welcome.imported" class="row legacy"><Database />历史记录与设置已校验并导入。</div>
    <div class="dialog-actions row">
      <button class="flat" :disabled="busy" @click="getCurrentWindow().close()">稍后</button>
      <button
        class="flat"
        :disabled="busy"
        title="在浏览器中查看 GitHub 最新发布"
        @click="action(() => invoke('open_releases'))"
      >
        查看新版
      </button>
      <span class="spacer" />
      <button :disabled="busy" @click="preview">先看看</button>
      <button class="primary" :disabled="busy" @click="begin">开始记录<ArrowRight /></button>
    </div>
  </DialogBox>
</template>
