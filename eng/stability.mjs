// 在已完成实机安装验收的隔离 Windows 测试账户运行。只读汇总，不执行安装、重启、传输或服务操作。
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { appendFileSync, mkdirSync, realpathSync, statSync, writeFileSync } from 'node:fs'
import { isAbsolute, join, relative, resolve, sep } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { setTimeout as wait } from 'node:timers/promises'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { inspectCandidate } from './candidate.mjs'

const minute = 60_000
const day = 1440 * minute
const mib = 1024 ** 2
const total = (rows, key) => rows.reduce((sum, row) => sum + row[key], 0)

// 只读取目标分钟的总量与匿名未归属量。查询不返回进程名、规则、网页或标题。
export function readCoverage(path, start, end) {
  assert.ok(start % 60 === 0 && end % 60 === 0 && end > start)
  const db = new DatabaseSync(path, { readOnly: true, timeout: 3000 })
  try {
    db.exec('PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;')
    assert.equal(
      db.prepare('PRAGMA integrity_check').get().integrity_check,
      'ok',
      '统计库完整性检查未通过',
    )
    const rows = db
      .prepare(
        'SELECT at,observed,device,perapp,lost,rx,tx FROM network WHERE at>=? AND at<? ORDER BY at',
      )
      .all(start, end)
    const unassigned = db
      .prepare(
        "SELECT coalesce(sum(rx+tx),0) AS unknownDirect, coalesce(sum(proxy_rx+proxy_tx),0) AS unknownProxy FROM flow WHERE at>=? AND at<? AND app=':unknown'",
      )
      .get(start, end)
    // 活跃和空闲只取状态与区间，在内存归并成分钟。不能把缺测或无使用记录直接算作空闲。
    const states = db
      .prepare(
        'SELECT max(start,?) AS a,min(end,?) AS b,state FROM activity WHERE start<? AND end>? ORDER BY start',
      )
      .all(start, end, end, start)
    const idle = new Map()
    for (const { a, b, state } of states) {
      if (state !== 2) continue
      for (let t = Math.floor(a / 60) * 60; t < b; t += 60) {
        idle.set(t, (idle.get(t) ?? 0) + Math.min(b, t + 60) - Math.max(a, t))
      }
    }
    const seconds = end - start
    const observed = total(rows, 'observed')
    return {
      start,
      end,
      seconds,
      observed,
      missing: seconds - observed,
      device: total(rows, 'device'),
      perapp: total(rows, 'perapp'),
      lost: total(rows, 'lost'),
      rx: total(rows, 'rx'),
      tx: total(rows, 'tx'),
      ...unassigned,
      idleMinutes: rows
        .filter((row) => row.observed === 60 && idle.get(row.at) === 60)
        .map((row) => row.at),
    }
  } finally {
    db.close()
  }
}

// PID 复用、程序重启、跳时和中断都中止本轮，不把中途重开的进程接到前一段曲线上。
export function interval(previous, next) {
  assert.equal(previous.identity, next.identity, '桌面进程或服务已重启')
  const elapsed = (next.time - previous.time) / 1000
  assert.ok(elapsed >= 30 && elapsed <= 90, '观测时钟异常或漏采')
  assert.ok(previous.processors === next.processors && next.processors > 0, 'CPU 数量异常')
  const delta = next.cpuSeconds - previous.cpuSeconds
  assert.ok(delta >= 0 && delta <= elapsed * next.processors + 1, 'CPU 计数器回退或跳变')
  return {
    start: previous.time,
    end: next.time,
    cpu: (100 * delta) / elapsed / next.processors,
    tray: ![previous.window, next.window, previous.webProcesses, next.webProcesses].some(Boolean),
    resident: next.resident,
    committed: next.committed,
    handles: next.handles,
    webProcesses: next.webProcesses,
    webResident: next.webResident,
    webCommitted: next.webCommitted,
    database: next.database,
    wal: next.wal,
  }
}

// 只有两个端点均为托盘且涉及的每一分钟都确认为空闲，才能进入空闲指标。
export function summarize(samples, coverage) {
  assert.ok(samples.length > 0, '缺少有效区间')
  const idle = new Set(coverage.idleMinutes)
  const tray = samples.filter((row) => {
    if (!row.tray) return false
    for (let t = Math.floor(row.start / minute) * 60; t * 1000 < row.end; t += 60) {
      if (!idle.has(t)) return false
    }
    return true
  })
  const active = samples.filter((row) => !row.tray)
  const stats = (rows) => {
    if (!rows.length) return null
    const seconds = rows.reduce((sum, row) => sum + (row.end - row.start) / 1000, 0)
    const cpuPercent =
      rows.reduce((sum, row) => sum + (row.cpu * (row.end - row.start)) / 1000, 0) / seconds
    const residentMiB = total(rows, 'resident') / rows.length / mib
    return {
      seconds,
      cpuPercent,
      residentMiB,
      peakResidentMiB: Math.max(...rows.map((r) => r.resident)) / mib,
      peakPrivateMiB: Math.max(...rows.map((r) => r.committed)) / mib,
      peakHandles: Math.max(...rows.map((r) => r.handles)),
      peakWebViewMiB: Math.max(...rows.map((r) => r.webResident)) / mib,
    }
  }
  const first = samples[0],
    last = samples.at(-1)
  const elapsedMs = last.end - first.start
  const idleStats = stats(tray)
  const { idleMinutes, ...network } = coverage
  return {
    elapsedMs,
    completeDay:
      elapsedMs >= day &&
      coverage.seconds === 86400 &&
      first.start <= coverage.start * 1000 &&
      last.end >= coverage.end * 1000 &&
      samples.every((row, i) => i === 0 || row.start === samples[i - 1].end),
    network,
    idleSamples: idleMinutes.length,
    trayIdle: idleStats,
    windowOrWebView: stats(active),
    idleTarget: idleStats ? idleStats.cpuPercent < 0.5 && idleStats.residentMiB < 80 : null,
    databaseGrowth: last.database - first.database,
    walGrowth: last.wal - first.wal,
    firstIdle: stats(tray.slice(0, 10)),
    lastIdle: stats(tray.slice(-10)),
    reviewRequired: true,
  }
}

// 使用受保护安装记录和候选包内两个程序的摘要配对。底层错误不拷贝到公开结果。
function measure(candidate, path, verify) {
  const script = fileURLToPath(new URL('./Read-Stability.ps1', import.meta.url))
  const args = [
    '-NoProfile',
    '-NonInteractive',
    '-File',
    script,
    '-Version',
    candidate.version,
    '-DesktopHash',
    candidate.desktopSha256,
    '-NetworkHash',
    candidate.networkSha256,
  ]
  if (verify) args.push('-VerifyFiles')
  const data = JSON.parse(
    execFileSync('pwsh.exe', args, { encoding: 'utf8', windowsHide: true, timeout: 25_000 }),
  )
  return {
    ...data,
    database: statSync(path).size,
    wal: statSync(path + '-wal', { throwIfNoEntry: false })?.size ?? 0,
  }
}

// 一次性前台验收工具，每分钟追加一条汇总。无计划任务或自动重试，失败保留已写证据。
async function observe(directory, outputParent) {
  assert.ok(directory && outputParent, '用法 node eng/stability.mjs <候选包目录> <仓库外已有验收目录>')
  const candidate = inspectCandidate(directory)
  const root = realpathSync(fileURLToPath(new URL('../', import.meta.url)))
  const output = realpathSync(outputParent)
  const rel = relative(root, output)
  assert.ok(isAbsolute(rel) || rel === '..' || rel.startsWith('..' + sep), '请将验收记录保存在工作树外')
  const path = join(process.env.LOCALAPPDATA, 'Ttg', 'v2', 'usage.db')
  let previous = measure(candidate, path, true)
  const start = previous.time
  const folder = join(output, 'Ttg-' + candidate.version + '-' + start)
  mkdirSync(folder)
  const save = (name, value) =>
    writeFileSync(join(folder, name), JSON.stringify(value, null, 2) + '\n', { flag: 'wx' })
  save('start.json', {
    candidate,
    start,
    system: previous.system,
    processors: previous.processors,
    service: 'running',
    database: previous.database,
    wal: previous.wal,
  })
  console.log('开始 24 小时观测。输出目录', folder)
  const samples = []
  const timer = performance.now()
  const from = Math.ceil(start / minute) * 60
  // 再观察两个边界分钟，确保选取的 1440 个完整分钟已经写入数据库。
  for (let i = 1; i <= 1442; i++) {
    await wait(Math.max(0, timer + i * minute - performance.now()))
    const next = measure(candidate, path, i === 1442)
    assert.ok(
      Math.abs(next.time - start - (performance.now() - timer)) < 15_000,
      '系统时间发生变化，终止本轮',
    )
    const sample = interval(previous, next)
    samples.push(sample)
    appendFileSync(join(folder, 'minutes.jsonl'), JSON.stringify(sample) + '\n')
    previous = next
  }
  const coverage = readCoverage(path, from, from + 86400)
  const summary = summarize(samples, coverage)
  save('summary.json', { candidate, start, end: previous.time, ...summary })
  console.log('观测结束，请复核首中尾传输、缺测、资源增长和异常记录。')
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await observe(process.argv[2], process.argv[3])
}
