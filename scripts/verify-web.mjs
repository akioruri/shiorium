// Read-only HTTP checks for a running lab web with the README fixtures.
import assert from 'node:assert/strict'
import { request } from 'node:http'

const port = Number(process.env.SHIORIUM_WEB_PORT ?? 8788)
const origin = 'http://127.0.0.1:' + port
const headers = { 'X-Shiorium': 'lab', 'Content-Type': 'application/json' }
const api = async (path, body, expected = 200) => {
  const response = await fetch(origin + '/api/' + path, {
    headers: { ...headers, Origin: origin },
    method: body ? 'POST' : 'GET',
    body: body ? JSON.stringify(body) : undefined,
  })
  assert.equal(response.status, expected, path)
  if (expected === 200) {
    assert.equal(response.headers.get('cache-control'), 'no-store')
    return response.json()
  }
}

const index = await fetch(origin)
assert.equal(index.status, 200)
assert.match(await index.text(), /<title>Shiorium<\/title>/)
assert.equal((await fetch(origin + '/api/overview')).status, 403)
assert.equal(
  (
    await fetch(origin + '/api/overview', {
      headers: { ...headers, Origin: 'https://other.invalid' },
    })
  ).status,
  403,
)
const unexpectedHost = await new Promise((resolve, reject) => {
  request(origin + '/api/overview', { headers: { ...headers, Host: 'other.invalid' } }, (response) => {
    response.resume()
    resolve(response.statusCode)
  })
    .on('error', reject)
    .end()
})
assert.equal(unexpectedHost, 403)

const { data } = await api('overview')
assert.ok(data.documents.length, 'Import and index the README fixtures first')
assert.ok(data.jobs.length <= 100)
const published = new Set(data.documents.map((doc) => doc.version))
const history = data.jobs.find((job) => !published.has(job.id))
if (history) await api('versions/' + history.id + '/chunks', null, 404)
await api('versions/00000000-0000-0000-0000-000000000000/chunks?offset=-1', null, 400)
await api('search', { query: '  ', mode: 'hybrid' }, 400)
await api('search', { query: 'ITEM_CODE', mode: 'other' }, 400)

for (const mode of ['hybrid', 'keyword', 'vector']) {
  const { hits } = await api('search', { query: 'ITEM_CODE', mode })
  assert.equal(hits.actual, mode)
  assert.ok(hits.results.length, 'Expected an indexed fields.md using offline vectors')
  for (const hit of hits.results) {
    assert.ok(published.has(hit.version_id))
    assert.equal(hit.cosine_similarity == null, hit.vector_rank == null)
    if (hit.vector_rank != null) assert.ok(Math.abs(hit.cosine_similarity) <= 1.000001)
  }
  const first = hits.results[0]
  const chunks = await api('versions/' + first.version_id + '/chunks?offset=' + first.ordinal)
  assert.equal(chunks[0].id, first.id)
  assert.equal(chunks[0].body, first.body)
  assert.ok(chunks.length <= 12)
}
console.log('Lab web checks passed')
