// 编译完成后在构建机生成配对摘要。安装器绝不从可被替换的自定义安装目录计算可信值。
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const root = new URL('../', import.meta.url)
const desktop = readFileSync(new URL('target/release/TtgDesktop.exe', root))
const service = readFileSync(new URL('target/release/ttg-network.exe', root))
// Tauri 会在封装前把可执行文件中的安装类型写为 NSS。实际包中的字节还会被独立回读比对。
const marker = Buffer.from('__TAURI_BUNDLE_TYPE_VAR_UNK')
const offset = desktop.indexOf(marker)
if (offset >= 0) desktop.write('NSS', offset + marker.length - 3, 'ascii')
assert.ok(desktop.includes(Buffer.from('__TAURI_BUNDLE_TYPE_VAR_NSS')), '未找到 NSIS 产品标识')
const hash = (data) => createHash('sha256').update(data).digest('hex')
const gen = new URL('src-tauri/gen/', root)
mkdirSync(gen, { recursive: true })
writeFileSync(
  fileURLToPath(new URL('network-pair.nsh', gen)),
  '!define TTG_DESKTOP_SHA256 "' +
    hash(desktop) +
    '"\n!define TTG_NETWORK_SHA256 "' +
    hash(service) +
    '"\n',
)
