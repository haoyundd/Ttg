// 候选包按完整提交号和 SHA-256 归档。交付目录被后续构建复用时，既有验收对象不会被替换。
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { constants, copyFileSync, mkdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const read = (dir, name) => readFileSync(join(dir, name))
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex').toUpperCase()

// 先检查版本与固定文件名，再读取附件。外部记录不得指定可执行路径。
export function inspectCandidate(directory) {
  const record = JSON.parse(read(directory, 'build.json'))
  assert.equal(record.verified, true, '需要来自干净提交的完整构建')
  assert.match(record.commit, /^[a-f0-9]{40}$/)
  assert.match(record.version, /^\d+\.\d+\.\d+$/)
  assert.equal(record.name, 'Ttg_' + record.version + '_x64-setup.exe')
  for (const hash of [record.sha256, record.desktopSha256, record.networkSha256]) {
    assert.match(hash, /^[A-F0-9]{64}$/)
  }
  const installer = read(directory, record.name)
  assert.ok(installer.length > 0)
  assert.equal(installer.length, record.bytes, '候选包字节数不符')
  assert.equal(sha256(installer), record.sha256, '候选包内容与构建记录不符')
  assert.equal(
    read(directory, record.name + '.sha256')
      .toString('ascii')
      .trimEnd(),
    record.sha256 + '  ' + record.name,
    '候选包校验文件不符',
  )
  return record
}

// 只创建新文件。已存在的归档必须是同一份记录和同一份文件，不能覆盖中断或损坏的归档。
export function archiveCandidate(directory, base, verifyOnly = false) {
  const record = inspectCandidate(directory)
  const destination = join(base, record.commit + '-' + record.sha256)
  if (!verifyOnly) {
    mkdirSync(base, { recursive: true })
    try {
      mkdirSync(destination)
      for (const file of [record.name, record.name + '.sha256', 'build.json']) {
        copyFileSync(join(directory, file), join(destination, file), constants.COPYFILE_EXCL)
      }
    } catch (error) {
      if (error.code !== 'EEXIST') throw error
    }
  }
  assert.ok(statSync(destination).isDirectory())
  assert.deepEqual(inspectCandidate(destination), record, '归档与交付记录不一致')
  for (const file of [record.name, record.name + '.sha256', 'build.json']) {
    assert.ok(read(directory, file).equals(read(destination, file)), file + ' 与归档不一致')
  }
  return destination
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [, , mode, directory, base] = process.argv
  assert.ok(['archive', 'verify'].includes(mode))
  console.log('候选包三份文件已独立回读核验', archiveCandidate(directory, base, mode === 'verify'))
}
