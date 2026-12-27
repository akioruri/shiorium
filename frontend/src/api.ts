export type Mode = 'hybrid' | 'keyword' | 'vector'
export interface Folder {
  id: string
  parent_id: string | null
  name: string
  created_at: string
}
export interface Doc {
  folder_id: string | null
  id: string
  name: string
  version: string | null
  revision: number | null
  latest_revision: number
  latest_id: string
  compatible: boolean | null
  updated: string
  chunks: number
  body_bytes: number
  state: string
}
export interface Job {
  id: string
  document: string
  name: string
  revision: number
  created_at: string
  state: string
  total: number
  processed: number
  attempts: number
  active: boolean
  error_code: string | null
}
export interface Library {
  id: string
  name: string
  description: string
  documents: number
  is_default: boolean
  create: boolean
  manage: boolean
  upload: boolean
  edit: boolean
  delete: boolean
  download: boolean
}
export interface Overview {
  id: string
  libraries: Library[]
  name: string
  dimensions: number
  profile: string
  data: {
    folders: Folder[]
    documents: Doc[]
    jobs: Job[]
    versions: number
    pending: number
    failed: number
  }
}
export interface Chunk {
  id: string
  section: string[]
  body: string
  ordinal: number
  tokens: number
  start: number
  end: number
}
export interface Hit {
  id: string
  document_id: string
  version_id: string
  name: string
  body: string
  ordinal: number
  section: string[]
  score: number
  cosine_similarity: number | null
  keyword_rank: number | null
  vector_rank: number | null
}
export interface Results {
  elapsed: number
  hits: { results: Hit[]; actual: Mode; warning: string | null }
}
export async function api<T>(
  url: string,
  data?: object,
  kb?: string,
  method = data ? 'POST' : 'GET',
): Promise<T> {
  const file = data instanceof File
  const response = await fetch('/api/' + url, {
    headers: {
      'x-shiorium': 'lab',
      'content-type': file ? 'application/octet-stream' : 'application/json',
      ...(kb ? { 'x-shiorium-library': kb } : {}),
    },
    method,
    body: file ? data : data ? JSON.stringify(data) : undefined,
    signal: AbortSignal.timeout(file ? 120000 : 20000),
  })
  if (!response.ok) throw new Error(String(response.status))
  return response.json()
}

export async function download(kb: string, doc: Doc) {
  const response = await fetch('/api/libraries/' + kb + '/documents/' + doc.id + '/original', {
    headers: { 'x-shiorium': 'lab' },
  })
  if (!response.ok) throw new Error(String(response.status))
  const link = document.createElement('a')
  link.href = URL.createObjectURL(await response.blob())
  link.download = doc.name
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 30000)
}
