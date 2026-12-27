// Only mutate the unique temporary libraries created by this test.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { setTimeout as delay } from 'node:timers/promises'

const origin = 'http://127.0.0.1:' + Number(process.env.SHIORIUM_WEB_PORT ?? 8788)
const headers = { 'x-shiorium': 'lab', Origin: origin }
const library = (id) => 'libraries/' + id
const documents = (id) => library(id) + '/documents'
const temporary = new Set()
async function call(method, path, data, expected = 200, kb) {
  const binary = typeof data === 'string'
  const result = await fetch(origin + '/api/' + path, {
    method,
    headers: {
      ...headers,
      'Content-Type': binary ? 'application/octet-stream' : 'application/json',
      ...(kb ? { 'x-shiorium-library': kb } : {}),
    },
    body: binary ? data : JSON.stringify(data),
  })
  assert.equal(result.status, expected, method + ' ' + path + ' ' + result.status)
  if (expected === 200) return path.endsWith('/original') ? result.text() : result.json()
}
const overview = (id) => call('GET', 'overview', undefined, 200, id)
async function create() {
  const { id } = await call('POST', 'libraries', { name: 'web-test-' + randomUUID() })
  temporary.add(id)
  return id
}
async function remove(id) {
  assert.ok(temporary.has(id))
  const { name, data } = await overview(id)
  await call('DELETE', library(id), { name, documents: data.documents.length })
  temporary.delete(id)
}
async function indexed(id, count) {
  for (let n = 0; n < 120; n++) {
    const { data } = await overview(id)
    if (data.documents.length === count && data.documents.every((doc) => doc.state === 'done'))
      return data.documents
    await delay(250)
  }
  throw new Error('Indexing timeout')
}
try {
  const a = await create(),
    b = await create()
  const name = '索引测试-' + randomUUID()
  await call('PATCH', library(a), { name, description: 'temporary' })
  await call('PATCH', library(b), { name }, 409)
  assert.equal((await overview(a)).name, name)
  const text = 'Shiorium UNIQUE_TEST_DOCUMENT 版本一'
  const upload = (file, body, code = 200, prev = '') =>
    call('POST', documents(a) + '?name=' + encodeURIComponent(file) + prev, body, code)
  await upload('../bad.txt', text, 400)
  await upload('空.txt', ' ', 422)
  await upload('a.pdf', text, 400)
  const { version } = await upload('测试.md', text)
  await upload('测试.md', text, 409)
  assert.equal((await upload('测试.md', text, 200, '&previous=' + version)).unchanged, true)
  await upload('共享.md', text)
  let docs = await indexed(a, 2)
  const file = docs.find((d) => d.version === version)
  const other = docs.find((d) => d.version !== version)
  const endpoint = documents(a) + '/' + file.id
  const original = endpoint + '/original'
  assert.equal(await call('GET', original), text)
  await call('PATCH', documents(b) + '/' + file.id, { name: 'changed.md', latest_id: version }, 409)
  await call('GET', documents(b) + '/' + file.id + '/original', undefined, 404)
  await call('GET', 'versions/' + version + '/chunks', undefined, 404, b)
  const search = (id) => call('POST', 'search', { query: 'UNIQUE_TEST_DOCUMENT', mode: 'keyword' }, 200, id)
  assert.equal((await search(b)).hits.results.length, 0)
  await call('PATCH', endpoint, { name: other.name, latest_id: version }, 409)
  await call('PATCH', endpoint, { name: '新名称.md', latest_id: version })
  assert.ok((await search(a)).hits.results.some((hit) => hit.name === '新名称.md'))
  await call('DELETE', documents(a) + '/' + other.id, { name: other.name, latest_id: other.latest_id })
  await delay(1300)
  assert.equal(await call('GET', original), text)
  await upload('新名称.md', text + ' 更新', 200, '&previous=' + version)
  docs = await indexed(a, 1)
  assert.equal(docs[0].revision, 2)
  assert.equal(await call('GET', original), text + ' 更新')
  await call('GET', 'versions/' + version + '/chunks', undefined, 404, a)
  await call('DELETE', endpoint, { name: '新名称.md', latest_id: version }, 409)
  await call('DELETE', endpoint, { name: docs[0].name, latest_id: docs[0].latest_id })
  assert.equal((await overview(a)).data.jobs.length, 0)
  assert.equal((await search(a)).hits.results.length, 0)
  await upload('clear.txt', text)
  await indexed(a, 1)
  await call('DELETE', library(a), { name, documents: 0 }, 409)
  // Nested directories, sibling uniqueness, moves and deletion snapshots.
  const base = library(a) + '/folders'
  const createFolder = (name, parent_id = null, status = 200) =>
    call('POST', base, { name, parent_id }, status)
  const { id: parent } = await createFolder('项目')
  const { id: child } = await createFolder('设计', parent)
  const { id: leaf } = await createFolder('图纸', child)
  await createFolder('设计', parent, 409)
  await createFolder('..', null, 400)
  await createFolder('a/b', null, 400)
  await createFolder('clear.txt', null, 409)
  await call('PATCH', base + '/' + child, { name: '资料', parent_id: parent })
  const { id: foreign } = await call('POST', library(b) + '/folders', { name: 'foreign' })
  await createFolder('跨库', foreign, 404)
  await upload('a.txt', text, 404, '&folder_id=' + foreign)
  await call('GET', base + '/' + foreign, undefined, 404)
  const [initial] = await indexed(a, 1)
  const path = documents(a) + '/' + initial.id
  const move = (from, destination, status = 200) =>
    call(
      'POST',
      path + '/move',
      { from, destination, name: initial.name, latest_id: initial.latest_id },
      status,
    )
  const hit = (await search(a)).hits.results[0]
  await move(null, foreign, 404)
  await move(null, leaf)
  await move(null, parent, 409)
  assert.equal((await search(a)).hits.results[0].id, hit.id)
  assert.equal((await overview(a)).data.documents[0].folder_id, leaf)
  await call('DELETE', path, { name: initial.name, latest_id: initial.latest_id }, 409)
  await move(leaf, 'root')
  await upload('clear.txt', text, 200, '&folder_id=' + leaf)
  await indexed(a, 2)
  await move(null, leaf, 409)
  const stale = await call('GET', base + '/' + parent)
  assert.equal(stale.folders, 2)
  assert.equal(stale.documents, 1)
  await createFolder('新增', parent)
  await call('DELETE', base + '/' + parent, stale, 409)
  const fresh = await call('GET', base + '/' + parent)
  await call('DELETE', base + '/' + parent, fresh)
  assert.equal((await overview(a)).data.folders.length, 0)
  assert.equal((await overview(a)).data.jobs.length, 1)
  await delay(1300)
  assert.equal(await call('GET', path + '/original'), text)
  await remove(a)
  await call('GET', 'overview', undefined, 403, a)
  console.log('Web management checks passed')
} finally {
  for (const id of temporary) await remove(id)
}
