export type Page = 'overview' | 'apps' | 'network' | 'timeline' | 'report' | 'settings' | 'web'
export type Presence = 'active' | 'idle' | 'off' | 'inputUnknown' | 'displayUnknown'
export type Channel = 'direct' | 'proxy'
export type NetworkServiceStatus =
  'missing' | 'stopped' | 'damaged' | 'disabled' | 'running' | 'conflict' | 'restricted' | 'unverified'
export interface Rule {
  label: string
  category: string
  hidden: boolean
  proxy: boolean
  dailyMib: number
  monthlyMib: number
}
export type WebMode = 'off' | 'sites' | 'pages'
export type Browser = 'chrome' | 'msedge'
export interface WebSettings {
  mode: WebMode
  activeOnly: boolean
  onlyListed: boolean
  domains: string[]
}
export interface WebStat {
  host: string
  pageId: string
  title: string
  browser: Browser
  screen: number
  active: number
  idle: number
  segments: number
  lastSeen: number
}
export interface Settings {
  web: WebSettings
  started: boolean
  paused: boolean
  closeToTray: boolean
  idleMinutes: number
  dayStart: number
  dailyMinutes: number
  dailyMib: number
  monthlyMib: number
  network: boolean
  autoUpdates: boolean | null
  rules: Record<string, Rule>
}
export interface Config {
  prefs: Settings
  autostart: boolean
  canImport: boolean
  hasUpgradeBackup: boolean
  startupBlocked: boolean
  startupUnavailable: boolean
  version: string
}
export interface Bytes {
  rx: number
  tx: number
}
export interface Channels {
  direct: Bytes
  proxy: Bytes
}
export interface Minute {
  bytes: Bytes
  observed: number
  device: number
  perapp: number
  lost: number
}
export interface Totals {
  screen: number
  active: number
  idle: number
  unknown: number
  net: Minute
  traffic: Channels
  contexts: [Channels, Channels, Channels, Channels]
}
export interface Slot extends Totals {
  at: number
}
export interface Activity {
  start: number
  end: number
  app: string
  state: Presence
}
export interface Usage {
  first: string
  last: string
  total: Totals
  apps: Record<string, Totals>
  slots: Slot[]
  timeline: Activity[]
}
export interface Budget {
  app: string
  channel: Channel | 'screen' | 'device'
  period: string
  used: number
  limit: number
  available: boolean
}
export interface WebData {
  hasWeb: boolean
  web: WebStat[]
}
export interface Data {
  report: Usage
  previous: Totals | null
  budgets: Budget[]
  icons: Record<string, string>
}
export interface Release {
  version: string
  notes: string
}
export interface Live {
  updates: {
    attempted: number | null
    checking: boolean
    succeeded: boolean
    unavailable: boolean
    pending: Release | null
  }
  webStatus: 'off' | 'paused' | 'inactive' | 'waiting' | 'observed' | 'skipped' | 'unavailable'
  lastWeb: number | null
  recording: boolean
  started: boolean
  network: 'disabled' | 'paused' | 'offline' | 'connecting' | 'live'
  networkError: string | null
  display: Presence | null
  error: string | null
  rates: { at: number; bytes: Bytes | null }[]
  apps: Record<string, Channels>
  appRateSeconds: number
  proxy: boolean
  today: string
  now: number
  lastAlert: string | null
}
export interface Query {
  first: string
  last: string
  timeline: boolean
  compare: boolean
  app: string | null
}
export type Row = { key: string; name: string; category: string; value: Totals }
export const ruleDefaults = (): Rule => ({
  label: '',
  category: '',
  hidden: false,
  proxy: false,
  dailyMib: 0,
  monthlyMib: 0,
})
