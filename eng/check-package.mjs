// 逐字节比对安装包和发布目录，只允许 Tauri 在封装时替换的 NSIS 三字节标记。
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { join } from 'node:path'
import assert from 'node:assert/strict'
// 对安装器及解包后的两个程序检查 UTF-8 / UTF-16 路径，不能只查压缩后的安装包。
function checkLocalPaths(bytes, name) {
  for (const dir of [process.env.USERPROFILE, process.cwd()].filter(Boolean)) {
    for (const path of [dir, dir.replaceAll('\\', '/')]) {
      for (const encoding of ['utf8', 'utf16le']) {
        assert.ok(!bytes.includes(Buffer.from(path, encoding)), name + ' 包含本机构建路径，禁止发布')
      }
    }
  }
}
const stage = process.argv[2]
checkLocalPaths(readFileSync(process.argv[3]), 'NSIS')
const pair = readFileSync(join('src-tauri', 'gen', 'network-pair.nsh'), 'utf8')
for (const [name, source, field] of [
  ['TtgDesktop.exe', 'TtgDesktop.exe', 'TTG_DESKTOP_SHA256'],
  ['TtgNetworkSetup.exe', 'ttg-network.exe', 'TTG_NETWORK_SHA256'],
]) {
  const original = readFileSync(join('target', 'release', source))
  const extracted = readFileSync(join(stage, name))
  checkLocalPaths(extracted, name)
  assert.equal(original.toString('ascii', 0, 2), 'MZ')
  assert.equal(original.readUInt16LE(original.readUInt32LE(0x3c) + 4), 0x8664)
  if (name === 'TtgDesktop.exe') {
    const marker = Buffer.from('__TAURI_BUNDLE_TYPE_VAR_UNK')
    const i = original.indexOf(marker)
    if (i !== -1) original.write('NSS', i + marker.length - 3, 'ascii')
  }
  assert.ok(extracted.equals(original), name + ' 与构建产物不一致')
  const hash = createHash('sha256').update(extracted).digest('hex')
  assert.ok(pair.includes('!define ' + field + ' "' + hash + '"'), name + ' 与安装器配对摘要不一致')
  // 检查解包后的 DLL 名称，防止构建选项退回动态 MSVC 运行库而仅在开发机上通过。
  assert.ok(
    !/(?:VCRUNTIME|MSVCP)14\d(?:_\d+)?\.dll\x00/i.test(extracted.toString('latin1')),
    name + ' 仍依赖单独安装的 MSVC 运行库',
  )
  console.log(name + ' x64 verified, ' + original.length + ' bytes')
}

// 同时检查实际交给 makensis 的脚本。上游模板或配置发生回退时，不能交付残缺的包。
const nsis = readFileSync(join('target', 'release', 'nsis', 'x64', 'installer.nsi'), 'utf8')
const hooks = readFileSync(join('src-tauri', 'windows', 'hooks.nsh'), 'utf8')
const networkFiles = readFileSync(join('src-tauri', 'windows', 'network-files.nsh'), 'utf8')
const { version } = JSON.parse(readFileSync('package.json', 'utf8'))
// 既核对磁盘上的原文也核对解包后的实际字节，漏装、版本错配、卸载遗漏都禁止交付。
for (const [name, source] of [
  ['LICENSE.txt', 'LICENSE'],
  ['THIRD-PARTY-NOTICES.txt', 'src-tauri/gen/THIRD-PARTY-NOTICES.txt'],
  ['Rust-Std-Notices.html', 'src-tauri/gen/Rust-Std-Notices.html'],
]) {
  const actual = readFileSync(join(stage, name))
  checkLocalPaths(actual, name)
  assert.ok(actual.equals(readFileSync(source)), name + ' 未按原文交付')
  const resource = 'Ttg-licenses\\' + name
  assert.ok(
    nsis.includes('/oname=' + resource) &&
      nsis
        .split('\n')
        .some((line) => line.trim().startsWith('Delete "$INSTDIR\\') && line.includes(resource)),
    name + ' 未配置对应的安装和卸载规则',
  )
}
const notices = readFileSync(join(stage, 'THIRD-PARTY-NOTICES.txt'), 'utf8')
for (const required of [
  'Apache ECharts',
  'The Apache Software Foundation',
  'Mike Bostock',
  'Lucide Contributors',
  'Bill Avery',
  'Microsoft.Web.WebView2',
  'The Rust Standard Library',
  'MPL-2.0',
  'SQLite',
  'nsis_tauri_utils 0.6.1',
]) {
  assert.ok(notices.includes(required), '缺少组件声明 ' + required)
}
assert.ok(nsis.includes('nsis_tauri_utils-0.6.1'), '请复核安装器插件的许可证')
assert.ok(!/RMDir[^\r\n]*\/r\s+[^\r\n]*Ttg-licenses/i.test(nsis), '不得递归删除许可目录')
console.log('已核对 MIT、第三方许可、Rust 标准库声明及安装卸载规则')
assert.ok(nsis.includes('!define VERSION "' + version + '"'), '安装器版本与程序不一致')
assert.ok(nsis.includes('!define MAINBINARYNAME "TtgDesktop"'), '桌面程序文件名已经改变')
assert.ok(nsis.includes('!define INSTALLMODE "perMachine"'), '安装范围已经改变')
assert.ok(nsis.includes('windows\\hooks.nsh"'), '没有加载服务安装钩子')
assert.ok(
  !nsis.includes('/oname=ttg-network.exe') &&
    !hooks.includes('"$INSTDIR\\ttg-network.exe" --') &&
    hooks.includes('!define TTG_NET_DIR "$PROGRAMFILES64\\Ttg"') &&
    hooks.includes('!insertmacro TtgExtractNetwork') &&
    networkFiles.includes('File "/oname=TtgNetworkSetup.exe"') &&
    hooks.includes('"TtgDesktopSHA256" "${TTG_DESKTOP_SHA256}"') &&
    hooks.includes('"TtgNetworkSHA256" "${TTG_NETWORK_SHA256}"') &&
    hooks.includes('"${TTG_NET_HELPER}" --remove') &&
    hooks.includes('!insertmacro TtgRemoveNetworkFiles') &&
    networkFiles.includes('Delete "${TTG_NET_HELPER}"'),
  '网络服务必须使用系统程序目录中的受保护助手，校验自身和客户端，支持卸载清理',
)
assert.ok(
  !nsis.includes('DeleteRegValue HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Run"'),
  '检测到未经归属校验的卸载清理',
)
for (const [section, hook] of [
  ['Section Install', 'PREINSTALL'],
  ['Section Uninstall', 'PREUNINSTALL'],
]) {
  const begin = nsis.indexOf(section)
  const body = nsis.slice(begin, nsis.indexOf('SectionEnd', begin))
  const before = body.indexOf('!insertmacro TtgRequireClosed')
  assert.ok(
    begin >= 0 && before >= 0 && before < body.indexOf('!insertmacro NSIS_HOOK_' + hook),
    '停用服务前必须先确认退出桌面端',
  )
}
assert.ok(
  hooks.includes('TtgDesktop.exe$\\" --background') &&
    hooks.includes('StrCmp $UpdateMode 1 ttg_keep_start'),
  '卸载时缺少登录项归属或升级检查',
)
const upgrade = readFileSync(join('src-tauri', 'windows', 'upgrade.nsh'), 'utf8')
assert.ok(
  upgrade.includes('!insertmacro TtgLegacyPolicy') &&
    hooks.includes('Call TtgDecideLegacy') &&
    hooks.includes('"${TTG_NET_HELPER}" --cleanup-legacy') &&
    !/Delete\s+"?\$INSTDIR\\ttg-network\.exe/i.test(hooks + networkFiles + nsis),
  '旧服务副本须由已配对的助手按安装记录核验，禁止按路径直接删除',
)
const init = nsis.slice(nsis.indexOf('Function .onInit'), nsis.indexOf('!include "webview2.nsh"'))
assert.ok(
  init.indexOf('Call RestorePreviousInstallLocation') >= 0 &&
    init.indexOf('Call TtgDetectExisting') > init.indexOf('Call RestorePreviousInstallLocation') &&
    nsis.includes('!insertmacro TtgMaintenancePages') &&
    nsis.includes('!define MUI_PAGE_CUSTOMFUNCTION_PRE TtgDirectoryPage') &&
    nsis.includes('!define ALLOWDOWNGRADES "false"') &&
    hooks.includes('windows\\upgrade.nsh'),
  '必须先恢复安装目录，再核对产品和版本',
)
assert.ok(
  !nsis.includes('Page custom PageReinstall') &&
    !nsis.includes('!insertmacro CheckIfAppIsRunning') &&
    !upgrade.includes('RmShutdown') &&
    !upgrade.includes('ExecWait') &&
    !nsis.includes('!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ConfirmShow'),
  '安装器不能先卸载、强制结束桌面端或错误提示清理历史数据',
)
console.log('NSIS hooks and upgrade guards verified')
