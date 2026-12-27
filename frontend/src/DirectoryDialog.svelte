<script lang="ts">
  import { tick } from 'svelte'
  import { X, AlertCircle, Folder, FolderOpen } from '@lucide/svelte'
  import { api, type Doc, type Folder as FolderEntry } from './api'
  import { type DirectoryIndex, type Directory, moveDocument } from './folders'

  type Action = 'new' | 'rename' | 'delete' | 'move'
  type Preview = { name: string; folders: number; documents: number; revision: string }
  let {
    t,
    index,
    changed,
  }: {
    t: (zh: string, en: string) => string
    index: DirectoryIndex
    changed: () => Promise<void>
  } = $props()
  let dialog: HTMLDialogElement
  let action = $state<Action>('new')
  let kb = $state('')
  let parent = $state<Directory>(null)
  let item = $state<FolderEntry>()
  let doc = $state<Doc>()
  let target = $state<Directory>(null)
  let name = $state('')
  let preview = $state<Preview>()
  let error = $state('')
  let busy = $state(false)
  let path = $derived('libraries/' + kb + '/folders' + (item ? '/' + item.id : ''))
  let populated = $derived(preview && (preview.documents > 0 || preview.folders > 0))
  let ready = $derived(
    action === 'delete'
      ? !!preview && (!populated || name === preview.name)
      : action === 'move'
        ? target !== doc?.folder_id
        : !!name.trim(),
  )
  let titles = $derived({
    new: t('新建文件夹', 'New folder'),
    rename: t('重命名文件夹', 'Rename folder'),
    delete: t('删除文件夹', 'Delete folder'),
    move: t('移动文件', 'Move file'),
  })
  export async function open(
    kind: Action,
    library: string,
    current: Directory,
    folder?: FolderEntry,
    file?: Doc,
  ) {
    if (busy) return
    kb = library
    action = kind
    parent = current
    item = folder
    doc = file
    target = file?.folder_id ?? null
    name = kind === 'rename' && folder ? folder.name : ''
    preview = undefined
    error = ''
    await tick()
    dialog.showModal()
    if (kind === 'delete') {
      busy = true
      try {
        preview = await api<Preview>(path)
        if (preview.name !== item?.name) {
          preview = undefined
          throw new Error('409')
        }
      } catch (e) {
        error = explain(e)
      } finally {
        busy = false
      }
      await tick()
    }
    dialog.querySelector<HTMLInputElement>('input')?.select()
  }
  function explain(e: unknown) {
    switch (e instanceof Error ? e.message : '') {
      case '400':
        return t(
          '请输入有效的文件夹名称，不能包含路径分隔符。',
          'Enter a valid folder name without path separators.',
        )
      case '403':
        return t('当前账号没有操作权限。', 'Permission denied.')
      case '404':
        return t('文件夹不存在，请刷新列表。', 'Folder not found. Refresh the list.')
      case '409':
        return action === 'delete'
          ? t('目录内容已改变，请刷新后重新确认。', 'Contents changed. Refresh before confirming.')
          : t('目标目录存在同名项目，或文件已变更。', 'Name conflict or stale file. Refresh and try again.')
      default:
        return t('操作未完成，请刷新后检查。', 'Operation failed. Refresh to check.')
    }
  }
  async function submit() {
    if (!ready || busy) return
    busy = true
    error = ''
    try {
      if (action === 'move' && doc) {
        await moveDocument(kb, doc, target)
      } else if (action === 'delete' && preview) {
        await api(path, { name: preview.name, revision: preview.revision }, undefined, 'DELETE')
      } else {
        await api(
          path,
          { name: name.trim(), parent_id: parent },
          undefined,
          action === 'new' ? 'POST' : 'PATCH',
        )
      }
      dialog.close()
      await changed()
    } catch (e) {
      error = explain(e)
    } finally {
      busy = false
    }
  }
</script>

<dialog
  class="manager directory-dialog"
  bind:this={dialog}
  aria-labelledby="dir-title"
  oncancel={(e) => {
    if (busy) e.preventDefault()
  }}
>
  <div class="dialoghead">
    <h2 id="dir-title">{titles[action]}</h2>
    <button class="icon" disabled={busy} aria-label={t('关闭', 'Close')} onclick={() => dialog.close()}>
      <X size={19} />
    </button>
  </div>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      void submit()
    }}
  >
    {#if action === 'delete'}
      <div class="remove-warning">
        <AlertCircle size={22} />
        <div>
          <strong>{item?.name}</strong>
          {#if preview}
            <p>
              {t(
                '将永久删除此文件夹及其中的 ' +
                  preview.folders +
                  ' 个子文件夹、' +
                  preview.documents +
                  ' 份文档，以及所有版本和索引。',
                'Permanently delete this folder, ' +
                  preview.folders +
                  ' subfolders, ' +
                  preview.documents +
                  ' documents, all versions and indexes.',
              )}
            </p>
          {:else if busy}<p>{t('正在统计内容…', 'Checking contents…')}</p>{/if}
        </div>
      </div>
      {#if populated}<label>
          {t('输入文件夹名称以确认', 'Type the folder name to confirm')}<input
            type="text"
            required
            autocomplete="off"
            bind:value={name}
          />
        </label>{/if}
    {:else if action === 'move'}
      <p class="destination">{t('将', 'Move')} <strong>{doc?.name}</strong> {t('移动到', 'to')}</p>
      <div class="destinations">
        <button type="button" aria-pressed={target === null} onclick={() => (target = null)}>
          <FolderOpen size={17} />{t('根目录', 'Root')}
        </button>
        {#each index.tree() as node (node.folder.id)}
          <button
            type="button"
            title={index.path(node.folder.id)}
            style:padding-left={Math.min(node.depth + 1, 10) * 16 + 12 + 'px'}
            aria-pressed={target === node.folder.id}
            onclick={() => (target = node.folder.id)}
          >
            <Folder size={17} />{node.folder.name}
          </button>
        {/each}
      </div>
      <small>{index.path(target) || t('根目录', 'Root')}</small>
    {:else}
      <p class="destination">{t('所在目录', 'Location')} · {index.path(parent) || t('根目录', 'Root')}</p>
      <label>
        {t('文件夹名称', 'Folder name')}<input
          type="text"
          required
          autocomplete="off"
          placeholder={t('输入文件夹名称', 'Enter folder name')}
          maxlength="255"
          bind:value={name}
        />
      </label>
    {/if}
    {#if error}<div role="alert" class="warning">{error}</div>{/if}
    <footer>
      <button type="button" class="secondary" disabled={busy} onclick={() => dialog.close()}>
        {t('取消', 'Cancel')}
      </button>
      <button class="primary" class:destructive={action === 'delete'} disabled={busy || !ready}>
        {busy
          ? t('处理中…', 'Working…')
          : action === 'delete'
            ? t('确认删除', 'Delete')
            : action === 'move'
              ? t('移动', 'Move')
              : action === 'new'
                ? t('创建', 'Create')
                : t('保存', 'Save')}
      </button>
    </footer>
  </form>
</dialog>
