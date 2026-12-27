import { api, type Doc, type Folder } from './api'

export type Directory = string | null

export function directoryIndex(folders: Folder[], docs: Doc[]) {
  const byId = new Map(folders.map((f) => [f.id, f]))
  const children = new Map<Directory, Folder[]>()
  const counts = new Map<Directory, number>()
  for (const folder of folders) {
    const siblings = children.get(folder.parent_id) ?? []
    siblings.push(folder)
    children.set(folder.parent_id, siblings)
  }
  for (const doc of docs) counts.set(doc.folder_id, (counts.get(doc.folder_id) ?? 0) + 1)
  function ancestors(id: Directory) {
    const result: Folder[] = []
    let folder = id ? byId.get(id) : undefined
    while (folder && result.length < folders.length) {
      result.push(folder)
      folder = folder.parent_id ? byId.get(folder.parent_id) : undefined
    }
    return result.reverse()
  }
  function path(id: Directory) {
    return ancestors(id)
      .map((f) => f.name)
      .join(' / ')
  }
  function tree(collapsed = new Set<string>()) {
    const list: { folder: Folder; depth: number; hasChildren: boolean }[] = []
    const stack = (children.get(null) ?? []).map((folder) => ({ folder, depth: 0 })).reverse()
    while (stack.length) {
      const { folder, depth } = stack.pop()!
      const nested = children.get(folder.id) ?? []
      list.push({ folder, depth, hasChildren: nested.length > 0 })
      if (!collapsed.has(folder.id)) {
        for (let i = nested.length - 1; i >= 0; i--) stack.push({ folder: nested[i], depth: depth + 1 })
      }
    }
    return list
  }
  return { byId, children, counts, ancestors, path, tree }
}
export type DirectoryIndex = ReturnType<typeof directoryIndex>

export async function moveDocument(kb: string, doc: Doc, destination: Directory) {
  await api('libraries/' + kb + '/documents/' + doc.id + '/move', {
    name: doc.name,
    latest_id: doc.latest_id,
    from: doc.folder_id,
    destination: destination ?? 'root',
  })
}
