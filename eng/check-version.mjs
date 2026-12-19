// 安装器、程序版本和仓库标签必须一致。包名和安装范围也是识别旧版的依据。
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const manifest = JSON.parse(readFileSync('package.json', 'utf8'))
const tauri = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'))
const installer = JSON.parse(readFileSync('src-tauri/installer.json', 'utf8'))
const cargo = readFileSync('Cargo.toml', 'utf8')
const lock = readFileSync('Cargo.lock', 'utf8')
const { version } = manifest
assert.match(version, /^(?:0|[1-9]\d{0,4})(?:\.(?:0|[1-9]\d{0,4})){2}$/)
assert.ok(version.split('.').every((v) => Number(v) <= 65535), '超出 Windows 文件版本范围')
assert.equal(tauri.version, version, 'Tauri 版本和 package.json 不一致')
assert.equal(
  cargo.match(/\[workspace.package\]\s+version = "([^"]+)"/)?.[1],
  version,
  'Cargo 工作区版本不匹配',
)
const packages = [...lock.matchAll(/^name = "(ttg(?:-[\w-]+)?)"\r?\nversion = "([^"]+)"/gm)]
assert.ok(packages.some(([, name]) => name === 'ttg'), '未找到桌面版的锁文件记录')
for (const [, name, value] of packages) assert.equal(value, version, name + ' 的锁文件版本不匹配')

assert.equal(tauri.productName, 'Ttg')
assert.equal(tauri.bundle.publisher, 'Ttg')
assert.equal(tauri.mainBinaryName, 'TtgDesktop')
assert.equal(tauri.identifier, 'io.github.haoyundd.ttg')
assert.equal(tauri.bundle.windows.nsis.installMode, 'perMachine')
assert.equal(installer.bundle.windows.allowDowngrades, false)
assert.equal(installer.bundle.windows.nsis.template, './gen/installer.nsi')
if (process.env.GITHUB_REF_TYPE === 'tag') {
  assert.equal(process.env.GITHUB_REF_NAME, 'v' + version, '发布标签与程序版本不匹配')
}
if (process.argv[2]) assert.equal(process.argv[2], version, '指定版本不是当前程序版本')
console.log('Ttg ' + version + ' · 已核对安装标识、桌面端和 ' + packages.length + ' 个 Rust 包')
