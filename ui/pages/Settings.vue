<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  Settings2,
  ShieldCheck,
  Bell,
  Database,
  Save,
  Trash2,
  Download,
  Eye,
  FolderOpen,
  ExternalLink,
} from 'lucide-vue-next'
import PanelBox from '../components/PanelBox.vue'
import WebOptions from '../components/WebOptions.vue'
import NetworkService from '../components/NetworkService.vue'
import { webModes } from '../web'
import {
  cfg,
  live,
  welcome,
  prefs,
  busy,
  save,
  action,
  saveFile,
  showApp,
  display,
  networkText,
} from '../session'
import { pad } from '../format'
import type { Settings } from '../models'
const editWeb = ref(false)
const draft = ref<Settings>(structuredClone(prefs.value!))
const start = ref(cfg.value!.autostart)
const hidden = computed(() => Object.keys(prefs.value?.rules ?? {}))
// 仅显示检查时间和结果，不将原始请求、错误信息或发布页内容放入状态栏。
const updateHint = computed(() => {
  if (draft.value.autoUpdates !== prefs.value?.autoUpdates) return '保存设置后生效'
  if (!draft.value.autoUpdates) return '仍可点击下方「查看新版」手动查看'
  const status = live.value?.updates
  if (status?.unavailable) return '本地检查记录不可用，请手动查看新版'
  if (status?.checking) return '正在检查 GitHub 上的公开版本…'
  if (!status?.attempted) return '等待首次检查'
  const at = new Date(status.attempted * 1000).toLocaleString('zh-CN', { hour12: false })
  return (status.succeeded ? '上次检查成功 · ' : '上次检查未完成 · ') + at
})
watch(prefs, (current, previous) => {
  if (!current) return
  if (current.started && !draft.value.started) {
    reset()
    return
  }
  // 后台暂停、备份和单条应用规则的修改不应覆盖尚未提交的偏好。
  draft.value = {
    ...draft.value,
    autoUpdates:
      previous?.autoUpdates === current.autoUpdates ? draft.value.autoUpdates : current.autoUpdates,
    rules: current.rules,
    web: current.web,
    started: current.started,
    paused: current.paused,
  }
})
async function submit() {
  const changed = !cfg.value?.startupUnavailable && start.value !== cfg.value?.autostart
  const consent = draft.value.autoUpdates === prefs.value?.autoUpdates ? null : draft.value.autoUpdates
  if (await save(draft.value, changed ? start.value : null, consent)) reset()
}
function reset() {
  draft.value = structuredClone(prefs.value!)
  start.value = cfg.value!.autostart
}
// 只允许两个固定入口，网址和本地目录均由 Rust 决定。
function openLocation(command: 'open_releases' | 'open_upgrade_backups') {
  void action(() => invoke(command))
}
function clear() {
  void action(() => invoke('clear_history'), '历史记录已清空')
}
</script>
<template>
  <form :inert="welcome.preview" class="stack preferences" @submit.prevent="submit">
    <div class="two-grid settings-grid">
      <PanelBox title="启动与记录" caption="GENERAL" :icon="Settings2">
        <label class="control"
          ><span
            >登录 Windows 后启动<small>{{
              cfg?.startupUnavailable
                ? '系统限制读取启动项，其他设置仍然可用'
                : cfg?.startupBlocked && start
                  ? '已被系统禁用，请在任务管理器的启动应用中启用'
                  : '静默进入系统托盘，不弹出主窗口'
            }}</small></span
          ><input v-model="start" type="checkbox" :disabled="cfg?.startupUnavailable"
        /></label>
        <label class="control"
          ><span>关闭窗口后继续记录<small>可从托盘菜单彻底退出</small></span
          ><input v-model="draft.closeToTray" type="checkbox"
        /></label>
        <label class="control"
          ><span>空闲判定<small>阅读和看视频仍计入屏幕时间</small></span
          ><span class="input-suffix"
            ><input v-model.number="draft.idleMinutes" type="number" required min="1" max="120" />
            分钟</span
          ></label
        >
        <label class="control"
          ><span>每日统计起点</span
          ><select v-model.number="draft.dayStart">
            <option v-for="h in 24" :key="h" :value="h - 1">{{ pad(h - 1) }}:00</option>
          </select></label
        >
      </PanelBox>
      <PanelBox title="额度与提醒" caption="ALERTS" :icon="Bell">
        <label class="control"
          ><span>每日屏幕使用时间</span
          ><span class="input-suffix"
            ><input v-model.number="draft.dailyMinutes" required type="number" min="0" max="1440" />
            分钟</span
          ></label
        >
        <label class="control"
          ><span>整机每日流量</span
          ><span class="input-suffix"
            ><input v-model.number="draft.dailyMib" required type="number" min="0" max="10000000" />
            MiB</span
          ></label
        >
        <label class="control"
          ><span>整机每月流量</span
          ><span class="input-suffix"
            ><input v-model.number="draft.monthlyMib" required type="number" min="0" max="10000000" />
            MiB</span
          ></label
        >
        <p class="note">
          0 表示不提醒。流量达到 80% 和 100% 时分别提醒一次，不限速、不断网。1 GiB = 1024 MiB。
        </p>
      </PanelBox>
      <PanelBox title="网络与隐私" caption="PRIVACY" :icon="ShieldCheck">
        <label class="control"
          ><span
            >分应用网络采集<small>{{ networkText }}</small></span
          ><input v-model="draft.network" type="checkbox"
        /></label>
        <NetworkService :draft-enabled="draft.network" />
        <div class="control">
          <span
            >网站统计 · {{ webModes[draft.web.mode]
            }}<small>仅支持 Chrome 和 Edge 普通窗口，单独保存授权。</small></span
          >
          <button type="button" class="small" :disabled="busy" @click="editWeb = true">网站设置</button>
        </div>
        <p class="note">不记录键盘内容和网络正文。网站统计默认关闭。</p>
        <h3>应用规则 · {{ hidden.length }}</h3>
        <div v-if="hidden.length" class="rules">
          <button v-for="key in hidden" :key="key" class="small" type="button" @click="showApp(key)">
            <Eye v-if="prefs?.rules[key].hidden" />{{ display(key)
            }}{{ prefs?.rules[key].hidden ? ' · 已隐藏' : '' }}
          </button>
        </div>
        <p v-else class="note">在应用详情中配置别名、分类、隐藏或流量额度。</p>
      </PanelBox>
      <PanelBox title="本地数据" caption="STORAGE" :icon="Database">
        <label class="control">
          <span
            >自动检查新版<small>每天最多检查一次。GitHub 接口限流时会另查发布页。手动安装。</small>
            <small aria-live="polite">{{ updateHint }}</small>
          </span>
          <input v-model="draft.autoUpdates" type="checkbox" />
        </label>
        <div class="control">
          <span>备份统计数据库<small>包含当前设置和已有网站记录，请妥善保管</small></span
          ><button type="button" class="small" :disabled="busy" @click="saveFile(true)">
            <Download />备份
          </button>
        </div>
        <div class="control">
          <span>清空使用历史<small>先暂停记录。此操作无法撤销，保留设置。</small></span
          ><button class="small danger" type="button" :disabled="busy || !prefs?.paused" @click="clear">
            <Trash2 />清空
          </button>
        </div>
        <div v-if="cfg?.hasUpgradeBackup" class="control">
          <span>升级前备份<small>清空历史和卸载都不会删除备份</small></span>
          <button
            type="button"
            class="small"
            :disabled="busy"
            @click="openLocation('open_upgrade_backups')"
          >
            <FolderOpen />打开目录
          </button>
        </div>
        <p class="note">
          从托盘退出后可直接安装新版。自 0.2.0 起，同一台电脑的同一 Windows
          账户会沿用数据和设置。格式升级前自动备份，不跨设备同步。
        </p>
      </PanelBox>
    </div>
    <div class="save-bar raised row">
      <span class="muted">Ttg v{{ cfg?.version }} · 本地模式</span>
      <button
        type="button"
        class="small"
        title="在浏览器中查看 GitHub 最新发布"
        :disabled="busy"
        @click="openLocation('open_releases')"
      >
        <ExternalLink />查看新版
      </button>
      <span class="spacer" />
      <button type="button" :disabled="busy" @click="reset">撤销修改</button>
      <button type="submit" class="primary" :disabled="busy"><Save />保存设置</button>
    </div>
  </form>
  <WebOptions v-if="editWeb" @close="editWeb = false" />
</template>
