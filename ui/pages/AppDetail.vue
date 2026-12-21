<script setup lang="ts">
import { computed, ref, watch, watchEffect } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Check, ArrowDown, ArrowUp } from 'lucide-vue-next'
import DialogBox from '../components/DialogBox.vue'
import AppMark from '../components/AppMark.vue'
import TrendChart from '../components/TrendChart.vue'
import { bytes, duration, sum } from '../format'
import {
  detail,
  go,
  busy,
  saveRule,
  prefs,
  display,
  query,
  report,
  hasApps,
  error,
  welcome,
} from '../session'
import { ruleDefaults, type Data, type Rule, type Slot } from '../models'
const key = detail.value
const rule = ref<Rule>({ ...ruleDefaults(), ...prefs.value?.rules[key] })
const hide = ref(false)
const v = computed(() => report.value?.apps[key])
const slots = ref<Slot[]>([])
const mode = ref<'time' | 'direct' | 'proxy'>('time')
const active = computed(() => (mode.value === 'time' ? 'direct' : mode.value))
// 切换日期或关闭详情后，旧查询即使更晚返回，也不能覆盖新的图表或弹出过期错误。
watchEffect((onCleanup) => {
  if (!v.value) return
  let valid = true
  onCleanup(() => {
    valid = false
  })
  void invoke<Data>('report', {
    query: { ...query.value, app: key, timeline: false, compare: false },
  })
    .then((data) => {
      if (valid) slots.value = data.report.slots
    })
    .catch((e) => {
      if (valid) error.value = String(e)
    })
})
watch(
  () => rule.value.hidden,
  () => (hide.value = false),
)
async function submit() {
  if (rule.value.hidden && !prefs.value?.rules[key]?.hidden && !hide.value) {
    hide.value = true
    return
  }
  if (await saveRule(key, rule.value)) detail.value = ''
}
</script>
<template>
  <DialogBox title="应用详情" caption="APPLICATION" class="detail" @close="detail = ''">
    <div class="row identity">
      <AppMark :app="key" />
      <h2 class="ellipsis">{{ display(key) }}</h2>
      <span class="caption ellipsis">{{ key }}.exe</span><span class="spacer" /><span class="mono"
        >{{ query.first }} — {{ query.last }}</span
      >
    </div>
    <template v-if="v">
      <div class="row detail-toolbar">
        <div class="segmented">
          <button :class="{ selected: mode === 'time' }" @click="mode = 'time'">时间</button
          ><button :class="{ selected: mode === 'direct' }" @click="mode = 'direct'">网络收发</button
          ><button :class="{ selected: mode === 'proxy' }" @click="mode = 'proxy'">本机代理</button>
        </div>
        <button v-if="key === 'chrome' || key === 'msedge'" class="small" @click="go('web', key)">
          网站统计
        </button>
        <span class="spacer" />
        <span v-if="mode === 'time'">前台 {{ duration(v.screen) }} · 活跃 {{ duration(v.active) }}</span>
        <span v-else class="row"
          ><ArrowDown /> {{ bytes(hasApps ? v.traffic[active].rx : null) }} <ArrowUp />
          {{ bytes(hasApps ? v.traffic[active].tx : null) }}</span
        >
      </div>
      <div class="inset graph detail-graph">
        <TrendChart
          v-if="slots.length"
          :slots="slots"
          :kind="mode === 'time' ? 'time' : 'traffic'"
          :channel="active"
        />
      </div>
      <div v-if="mode !== 'time'" class="split-values">
        <span v-for="(label, i) in ['前台', '后台', '离开', '未知']" :key="label"
          >{{ label }} {{ bytes(hasApps ? sum(v.contexts[i][active]) : null) }}</span
        >
      </div>
    </template>
    <p v-if="welcome.preview" class="note">完成首次设置后可以修改应用规则。</p>
    <form v-else @submit.prevent="submit">
      <div class="two-grid fields">
        <label
          >显示别名<input v-model.trim="rule.label" type="text" maxlength="60" :placeholder="key"
        /></label>
        <label
          >分类<input
            v-model.trim="rule.category"
            type="text"
            maxlength="24"
            list="groups"
            placeholder="未分类"
        /></label>
      </div>
      <datalist id="groups">
        <option v-for="g in ['学习', '工作', '娱乐', '社交', '工具']" :key="g">{{ g }}</option>
      </datalist>
      <div class="fields quotas">
        <label
          >每日额度 (MiB)<input
            v-model.number="rule.dailyMib"
            :disabled="rule.hidden"
            required
            type="number"
            min="0"
            max="10000000"
        /></label>
        <label
          >每月额度 (MiB)<input
            v-model.number="rule.monthlyMib"
            :disabled="rule.hidden"
            required
            type="number"
            min="0"
            max="10000000"
        /></label>
        <label
          >计量依据<select v-model="rule.proxy" :disabled="rule.hidden">
            <option :value="false">网络收发</option>
            <option :value="true">本机代理</option>
          </select></label
        >
      </div>
      <label class="control"
        ><span
          >隐藏此应用<small>历史记录会并入匿名分组，已有记录无法还原。隐藏期间停用单独提醒。</small></span
        ><input v-model="rule.hidden" type="checkbox"
      /></label>
      <div v-if="hide" class="warning">
        确认将历史归为匿名？<span v-if="key === 'chrome' || key === 'msedge'"
          >此浏览器已有的网站记录也会被永久清除。</span
        >可先取消并在设置中备份数据库。
      </div>
      <div class="dialog-actions row">
        <small>0 表示不提醒</small><span class="spacer" /><button type="button" @click="detail = ''">
          取消</button
        ><button :disabled="busy" type="submit" :class="hide ? 'danger' : 'primary'">
          <Check />{{ hide ? '确认匿名化' : '保存规则' }}
        </button>
      </div>
    </form>
  </DialogBox>
</template>
