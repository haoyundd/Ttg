// 逐字节比对安装包和发布目录，只允许 Tauri 在封装时替换的 NSIS 三字节标记。
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import assert from 'node:assert/strict'
const stage = process.argv[2]
for (const name of ['TtgDesktop.exe', 'ttg-network.exe']) {
  const original = readFileSync(join('target', 'release', name))
  const extracted = readFileSync(join(stage, name))
  assert.equal(original.toString('ascii', 0, 2), 'MZ')
  assert.equal(original.readUInt16LE(original.readUInt32LE(0x3c) + 4), 0x8664)
  if (name === 'TtgDesktop.exe') {
    const marker = Buffer.from('__TAURI_BUNDLE_TYPE_VAR_UNK')
    const i = original.indexOf(marker)
    if (i !== -1) original.write('NSS', i + marker.length - 3, 'ascii')
  }
  assert.ok(extracted.equals(original), name + ' 与构建产物不一致')
  console.log(name + ' x64 verified, ' + original.length + ' bytes')
}
