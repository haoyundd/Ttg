// 只在本次验证建立的隔离目录中生成文本样本和合成数据库，不读取系统进程或实际安装。
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { archiveCandidate, inspectCandidate } from './candidate.mjs'
import { interval, readCoverage, summarize } from './stability.mjs'

// 每个用例使用新路径。只写测试程序自己创建的文件。
function fixture() {
  mkdirSync('artifacts/checks', { recursive: true })
  return mkdtempSync('artifacts/checks/validation-')
}

test('绑定构建记录、安装包和校验文件，归档被修改后不能补写或误用', () => {
  const dir = fixture()
  const base = join(dir, 'candidates')
  const content = Buffer.from('synthetic candidate for local checks')
  const hash = createHash('sha256').update(content).digest('hex').toUpperCase()
  const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
  const name = `Ttg_${version}_x64-setup.exe`
  const info = {
    version,
    commit: 'e'.repeat(40),
    verified: true,
    sha256: hash,
    bytes: content.length,
    desktopSha256: 'D'.repeat(64),
    networkSha256: 'C'.repeat(64),
    name,
  }
  writeFileSync(join(dir, name), content)
  writeFileSync(join(dir, name + '.sha256'), hash + '  ' + name + '\n')
  writeFileSync(join(dir, 'build.json'), JSON.stringify(info))
  assert.throws(() => archiveCandidate(dir, base, true))
  const archived = archiveCandidate(dir, base)
  assert.deepEqual(inspectCandidate(archived), info)
  assert.equal(archiveCandidate(dir, base, true), archived)
  writeFileSync(join(archived, name), 'tampered')
  assert.throws(() => archiveCandidate(dir, base))
  assert.equal(readFileSync(join(archived, name), 'utf8'), 'tampered')
  writeFileSync(join(dir, name + '.sha256'), '0'.repeat(64) + '  ' + name)
  assert.throws(() => inspectCandidate(dir))
  writeFileSync(join(dir, 'build.json'), JSON.stringify({ ...info, verified: false }))
  assert.throws(() => inspectCandidate(dir))
})

test('只读汇总只截取完整分钟，区分服务缺测、事件丢失和未归属代理用量', () => {
  const path = join(fixture(), 'synthetic.db')
  const db = new DatabaseSync(path)
  try {
    db.exec(readFileSync('crates/storage/src/schema.sql', 'utf8'))
    db.exec(readFileSync('crates/storage/src/web.sql', 'utf8'))
    db.exec(
      'PRAGMA journal_mode=WAL; INSERT INTO network VALUES (60,500,800,60,60,60,0),(120,400,200,60,60,20,7),(240,1,2,60,60,60,0);' +
        "INSERT INTO flow VALUES(120,':unknown',3,1,2,4,5),(120,'private-process',0,999,999,999,999);" +
        "INSERT INTO activity VALUES(100,134,2,'private-process'),(134,180,2,'fake'),(180,200,1,'fake')",
    )
    const result = readCoverage(path, 120, 240)
    assert.deepEqual(result, {
      start: 120,
      end: 240,
      seconds: 120,
      observed: 60,
      missing: 60,
      device: 60,
      perapp: 20,
      lost: 7,
      rx: 400,
      tx: 200,
      unknownDirect: 3,
      unknownProxy: 9,
      idleMinutes: [120],
    })
    assert.ok(!JSON.stringify(result).includes('private-process'))
    assert.throws(() => readCoverage(path, 119, 240))
    assert.equal(db.prepare('select count(*) as n from network').get().n, 3)
  } finally {
    db.close()
  }
})

// 时间推进仅用于验证统计口径，不能作为实际稳定性结果。
function point(i) {
  return {
    identity: 'fixture',
    time: 120000 + i * 60000,
    cpuSeconds: 1 + i * 0.75,
    processors: 4,
    window: false,
    resident: 12 * 1024 ** 2,
    committed: 18 * 1024 ** 2,
    handles: 100,
    webProcesses: 0,
    webResident: 0,
    webCommitted: 0,
    database: 30000 + i,
    wal: 500,
  }
}

test('进程重启、计数器回退、缺失分钟和空结果都不能计为连续通过', () => {
  assert.throws(() => interval(point(0), { ...point(1), identity: 'restarted' }))
  assert.throws(() => interval(point(0), { ...point(1), cpuSeconds: 0 }))
  assert.throws(() => interval(point(0), point(2)))
  assert.throws(() => summarize([], {}))
  const summary = summarize([interval(point(0), point(1))], { seconds: 60, idleMinutes: [] })
  assert.equal(summary.completeDay, false)
  assert.equal(summary.idleTarget, null)
})

test('区分纯托盘、打开窗口及不确定时段，按逻辑处理器归一化 CPU', () => {
  const coverage = { start: 120, end: 86520, seconds: 86400, idleMinutes: [120, 180, 240] }
  const rows = Array.from({ length: 1440 }, (_, i) => interval(point(i), point(i + 1)))
  rows[1] = interval(point(1), { ...point(2), webProcesses: 4, webResident: 50 * 1024 ** 2 })
  const result = summarize(rows, coverage)
  assert.equal(result.completeDay, true)
  assert.equal(result.trayIdle.seconds, 120)
  assert.equal(result.trayIdle.cpuPercent, 0.3125)
  assert.equal(result.trayIdle.residentMiB, 12)
  assert.equal(result.windowOrWebView.peakWebViewMiB, 50)
  assert.equal(result.idleTarget, true)
  assert.equal(result.reviewRequired, true)
  rows.splice(180, 1)
  assert.equal(summarize(rows, coverage).completeDay, false)
})
