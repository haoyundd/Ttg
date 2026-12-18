import type { Browser, WebMode, WebStat } from './models'

export const webModes: Record<WebMode, string> = {
  off: '已关闭',
  sites: '仅记录域名',
  pages: '记录具体网页',
}
export const browserNames: Record<Browser, string> = { chrome: 'Chrome', msedge: 'Edge' }

export interface WebGroup {
  key: string
  host: string
  pageId: string
  title: string
  showId: boolean
  browsers: Set<Browser>
  identifiers: Set<string>
  screen: number
  active: number
  idle: number
  segments: number
  lastSeen: number
}

// 域名排名合并两个浏览器。进入具体网页后仍按本地标识分组，同名不同路径不会混在一起。
export function groupVisits(rows: WebStat[], byPage: boolean) {
  const groups = new Map<string, WebGroup>()
  for (const item of rows) {
    const key = byPage ? item.host + '/' + item.pageId : item.host
    const group: WebGroup = groups.get(key) ?? {
      key,
      host: item.host,
      pageId: byPage ? item.pageId : '',
      title: '',
      showId: false,
      browsers: new Set(),
      identifiers: new Set(),
      screen: 0,
      active: 0,
      idle: 0,
      segments: 0,
      lastSeen: 0,
    }
    group.browsers.add(item.browser)
    if (item.pageId) group.identifiers.add(item.pageId)
    if (byPage && item.title && (!group.title || item.lastSeen >= group.lastSeen))
      group.title = item.title
    group.screen += item.screen
    group.active += item.active
    group.idle += item.idle
    group.segments += item.segments
    group.lastSeen = Math.max(group.lastSeen, item.lastSeen)
    groups.set(key, group)
  }
  // 只有标题为空或同一域名内标题重名时才显示短编号。
  if (byPage) {
    const titles = new Map<string, WebGroup>()
    for (const group of groups.values()) {
      if (!group.pageId) continue
      const key = group.host + '/' + group.title
      const prior = titles.get(key)
      if (prior) prior.showId = true
      group.showId = !group.title || !!prior
      titles.set(key, group)
    }
  }
  return [...groups.values()]
}

// 站点模式产生的时段不反推网页。切换到网页模式后，这些数据保留为独立的匿名行。
export function pageLabel(group: WebGroup) {
  if (!group.pageId) return '仅记录域名的时段'
  return group.title || '未提供网页标题'
}
