import type { Bytes, Presence, Totals } from './models'
export const pad = (v: number) => String(v).padStart(2, '0')
export const sum = (b: Bytes) => b.rx + b.tx
export const clock = (stamp: number, seconds = false) => {
  const d = new Date(stamp * 1000)
  return pad(d.getHours()) + ':' + pad(d.getMinutes()) + (seconds ? ':' + pad(d.getSeconds()) : '')
}
export const monthDay = (stamp: number) => {
  const d = new Date(stamp * 1000)
  return pad(d.getMonth() + 1) + '/' + pad(d.getDate())
}
export const dateText = (value: string) => value.replaceAll('-', '.')
// 只使用 UTC 日期分量推移日历日期，避免受本地夏令时小时数变动影响。
export function shift(value: string, n: number) {
  const d = new Date(value + 'T00:00:00Z')
  d.setUTCDate(d.getUTCDate() + n)
  return d.toISOString().slice(0, 10)
}
export function calendar(value: string) {
  const d = new Date(value + 'T00:00:00')
  return dateText(value) + '  周' + '日一二三四五六'[d.getDay()]
}
export function duration(v: number | null, precise = false) {
  if (v == null) return '—'
  const h = Math.floor(v / 3600),
    m = Math.floor(v / 60) % 60,
    s = v % 60
  if (precise) return [h, m, s].map(pad).join(':')
  if (h) return h + ' 时 ' + pad(m) + ' 分'
  return m ? m + ' 分 ' + pad(s) + ' 秒' : s + ' 秒'
}
// 显示采用二进制单位，与流量额度的 MiB 保持一致。缺测一律显示横线。
export function parts(n?: number | null) {
  if (n == null) return ['—', ''] as const
  const i = Math.max(0, Math.min(4, Math.floor(Math.log(Math.max(1, n)) / Math.log(1024))))
  return [
    (n / 1024 ** i).toFixed(i === 0 ? 0 : i === 1 ? 1 : 2),
    ['B', 'KiB', 'MiB', 'GiB', 'TiB'][i],
  ] as const
}
export function bytes(n?: number | null, rate = false) {
  const [value, unit] = parts(n)
  return unit ? value + ' ' + unit + (rate ? '/s' : '') : value
}
// 锁屏时的零使用是有效样本。整段的屏幕或输入状态都未知时，不能把它展示成零。
export function hasTime(v: Totals, kind: 'screen' | 'active' | 'idle') {
  const screenKnown = v.screen > 0 || v.net.observed > v.unknown
  return screenKnown && (kind === 'screen' || v.screen === 0 || v.active + v.idle > 0)
}
export const states: Record<Presence, string> = {
  active: '活跃',
  idle: '空闲',
  off: '锁屏 / 息屏',
  inputUnknown: '输入未知',
  displayUnknown: '屏幕未知',
}
export const percent = (used: number, total: number) => (total ? Math.round((100 * used) / total) : 0)
export function difference(value: number, previous: number) {
  if (!previous) return value ? '新增' : '持平'
  const change = Math.round((value / previous - 1) * 100)
  return change === 0 ? '持平' : (change > 0 ? '↑ ' : '↓ ') + Math.abs(change) + '%'
}
