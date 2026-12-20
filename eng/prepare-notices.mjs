// 从锁定的 Windows 依赖图和 Vite 实际产物生成离线声明。脚本不联网，不把本机缓存路径写进安装包。
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'

const read = (path) =>
  readFileSync(path, 'utf8')
    .replace(/^\uFEFF/, '')
    .replaceAll('\r\n', '\n')
    .trim()
const generated = 'src-tauri/gen'
const supplied = 'eng/licenses'
const target = 'x86_64-pc-windows-msvc'
const texts = new Map()
const index = []
const sorted = (a, b) => (a < b ? -1 : a > b ? 1 : 0)
mkdirSync(generated, { recursive: true })

// 按完整正文去重，保留每个包与版权声明的对应关系。缺失许可时必须先核对上游。
function record(component, license, documents, source) {
  assert.ok(
    license && documents.length && documents.some((text) => text.length > 300),
    component + ' 缺少许可正文',
  )
  const references = new Set()
  for (const text of documents) {
    assert.ok(
      text && !text.includes('\uFFFD') && !text.includes('\0'),
      component + ' 许可文件为空或编码错误',
    )
    if (!texts.has(text)) texts.set(text, texts.size + 1)
    references.add('[' + texts.get(text) + ']')
  }
  index.push(
    component + '  ·  ' + license + '  ' + [...references].join(' ') + (source ? '\n  ' + source : ''),
  )
}

// 以桌面端和服务为入口，不含仅供开发和单元测试使用的依赖。保守纳入正常边上的过程宏。
const metadata = JSON.parse(
  execFileSync(
    'cargo.exe',
    [
      'metadata',
      '--locked',
      '--offline',
      '--format-version',
      '1',
      '--filter-platform',
      target,
      '--features',
      'ttg/custom-protocol',
    ],
    { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024, windowsHide: true },
  ),
)
const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]))
const selected = new Set()
function visit(id) {
  if (selected.has(id)) return
  selected.add(id)
  for (const dep of nodes.get(id).deps) {
    if (dep.dep_kinds.some((edge) => edge.kind === null)) visit(dep.pkg)
  }
}
for (const pkg of metadata.packages) {
  if (!pkg.source && ['ttg', 'ttg-network'].includes(pkg.name)) visit(pkg.id)
}
const packages = metadata.packages
  .filter((pkg) => pkg.source && selected.has(pkg.id))
  .sort((a, b) => sorted(a.name + '@' + a.version, b.name + '@' + b.version))
const root = (name) => {
  const pkg = packages.find((p) => p.name === name)
  assert.ok(pkg, '缺少依赖 ' + name)
  return dirname(pkg.manifest_path)
}
assert.ok(packages.length && packages.some((pkg) => pkg.name === 'rusqlite'), '没有解析到 Windows 依赖')
index.push('一、Rust 组件（按 Windows 目标的常规依赖计算，含构建时展开的宏）')
index.push('MPL-2.0 组件未经修改。各包下方提供相应版本的完整源代码下载地址。')
for (const pkg of packages) {
  assert.equal(
    pkg.source,
    'registry+https://github.com/rust-lang/crates.io-index',
    '非 crates.io 依赖需要单独核实来源',
  )
  const dir = dirname(pkg.manifest_path)
  const docs = readdirSync(dir, { withFileTypes: true })
    .filter((f) => f.isFile() && /^(?:licen[cs]e|copying|notice|copyright|unlicense)/i.test(f.name))
    .map((f) => f.name)
    .sort()
    .map((name) => read(join(dir, name)))
  // 部分子包只在上游仓库根目录提供许可证。无正文的例外仅匹配已核验的包和版本。
  const key = pkg.name + '@' + pkg.version
  if (key === 'alloc-stdlib@0.3.0') docs.push(read(join(root('alloc-no-stdlib'), 'LICENSE')))
  if (key === 'selectors@0.41.0') docs.push(read(join(root('cssparser'), 'LICENSE')))
  if (['webview2-com@0.39.1', 'webview2-com-macros@0.8.1', 'webview2-com-sys@0.39.1'].includes(key))
    docs.push(read(join(supplied, 'webview2-rs.txt')))
  record(
    key,
    pkg.license,
    docs,
    'https://crates.io/api/v1/crates/' + pkg.name + '/' + pkg.version + '/download',
  )
}

// Vite 提供运行时代码实际使用的包。另附根包及未包含在自动清单里的声明。
const frontend = JSON.parse(read('dist/.vite/licenses.json'))
index.push('\n二、前端组件和图标')
for (const name of [
  '@tauri-apps/api',
  '@vue/runtime-dom',
  'echarts',
  'lucide-vue-next',
  'tslib',
  'zrender',
]) {
  assert.ok(
    frontend.some((dep) => dep.name === name),
    '未找到前端组件 ' + name,
  )
}
for (const entry of frontend) {
  const docs = [entry.text]
  if (entry.name === 'echarts')
    docs.push(read('node_modules/echarts/NOTICE'), read('node_modules/echarts/licenses/LICENSE-d3'))
  if (entry.name === '@tauri-apps/api') docs.push(read('node_modules/@tauri-apps/api/LICENSE-MIT'))
  if (entry.name === 'tslib') {
    const tslib = realpathSync(join(dirname(realpathSync('node_modules/echarts')), 'tslib'))
    assert.equal(JSON.parse(read(join(tslib, 'package.json'))).version, entry.version)
    docs.push(read(join(tslib, 'CopyrightNotice.txt')))
  }
  record(
    entry.name + '@' + entry.version,
    entry.identifier,
    docs,
    'https://www.npmjs.com/package/' + entry.name + '/v/' + entry.version,
  )
}
const vue = JSON.parse(read('node_modules/vue/package.json'))
record(
  'vue@' + vue.version,
  vue.license,
  [read('node_modules/vue/LICENSE')],
  'https://github.com/vuejs/core',
)

// x64 加载器与 Microsoft.Web.WebView2 1.0.3800.47 原包逐字节核对。SDK 更新时不能沿用旧版本声明。
const loader = readFileSync(join(root('webview2-com-sys'), 'x64', 'WebView2LoaderStatic.lib'))
assert.equal(
  createHash('sha256').update(loader).digest('hex'),
  '89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8',
  '请重新核对 Microsoft WebView2 SDK 版本和许可',
)
index.push('\n三、运行库、嵌入式组件和安装程序')
record(
  'Microsoft.Web.WebView2@1.0.3800.47 (x64 loader)',
  'Microsoft license / NOTICE',
  ['webview2-LICENSE.txt', 'webview2-NOTICE.txt'].map((file) => read(join(supplied, file))),
  'https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47',
)
record(
  'NSIS 3.13',
  'NSIS COPYING',
  [read(join(supplied, 'nsis-3.13.txt'))],
  'https://nsis.sourceforge.io/License',
)
record(
  'nsis_tauri_utils 0.6.1',
  'MIT',
  [read(join(supplied, 'nsis-plugin.txt'))],
  'https://github.com/tauri-apps/nsis-tauri-utils/tree/nsis_tauri_utils-v0.6.1',
)
index.push('SQLite · public domain · https://www.sqlite.org/copyright.html')
const docdir = join(
  execFileSync('rustc.exe', ['--print', 'sysroot'], { encoding: 'utf8', windowsHide: true }).trim(),
  'share',
  'doc',
  'rust',
)
record(
  'The Rust Standard Library',
  'MIT OR Apache-2.0',
  ['MIT.txt', 'Apache-2.0.txt'].map((name) => read(join(docdir, 'licenses', name))),
  'https://thanks.rust-lang.org · 完整版权和例外见同目录的 Rust-Std-Notices.html',
)
const rustNotices = join(docdir, 'COPYRIGHT-library.html')
assert.match(read(rustNotices), /Copyright notices for The Rust Standard Library/)
assert.doesNotMatch(read(rustNotices), /<(?:script|iframe|object|embed|form|img)\b/i)
copyFileSync(rustNotices, join(generated, 'Rust-Std-Notices.html'))
const output = [
  'Ttg · 第三方组件及许可 / Third-party software notices',
  'Ttg 自有代码的 MIT 许可见同目录 LICENSE.txt。各组件保留原有版权、许可及例外。',
  '方括号中的编号对应后文的完整文本。多包共用的相同文本只收录一次。',
  '',
  ...index,
  '',
  '四、许可与署名原文',
  '',
  ...[...texts.entries()].map(([text, id]) => '[' + id + ']\n' + text + '\n'),
].join('\n')
writeFileSync(join(generated, 'THIRD-PARTY-NOTICES.txt'), output)
console.log(
  '已生成许可声明，涵盖 ' +
    packages.length +
    ' 个 Rust 依赖、' +
    frontend.length +
    ' 个前端打包依赖及随包组件，共 ' +
    texts.size +
    ' 份去重文本',
)
