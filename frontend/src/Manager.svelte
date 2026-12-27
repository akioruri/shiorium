<script lang="ts">
  import { tick } from 'svelte'
  import { X, FileText, UploadCloud, CheckCircle2, AlertCircle, LoaderCircle } from '@lucide/svelte'
  import { api, type Library, type Doc } from './api'
  type Action = 'create' | 'edit' | 'deleteLibrary' | 'rename' | 'deleteFile' | 'upload'
  type Item = {
    file: File
    previous?: string
    state: 'waiting' | 'uploading' | 'done' | 'error' | 'same'
    error?: string
  }
  let {
    t,
    docs,
    changed,
  }: {
    t: (zh: string, en: string) => string
    docs: Doc[]
    changed: (id?: string) => Promise<void>
  } = $props()
  let modal: HTMLDialogElement
  let picker = $state<HTMLInputElement>()
  let action = $state<Action>('create')
  let library = $state<Library>()
  let doc = $state<Doc>()
  let name = $state('')
  let description = $state('')
  let files = $state<Item[]>([])
  let busy = $state(false)
  let error = $state('')
  let dragging = $state(false)
  let suffix = $state('')
  let titles = $derived({
    create: t('新建知识库', 'New library'),
    edit: t('编辑知识库', 'Edit library'),
    deleteLibrary: t('删除知识库', 'Delete library'),
    rename: t('重命名文件', 'Rename file'),
    deleteFile: t('删除文件', 'Delete file'),
    upload: t('上传文件', 'Upload files'),
  })
  const deleting = $derived(action === 'deleteLibrary' || action === 'deleteFile')
  const selected = $derived(files.filter((i) => i.state === 'waiting' || i.state === 'error'))
  const finished = $derived(files.length > 0 && selected.length === 0 && !busy)
  const added = $derived(files.filter((i) => i.state === 'done' || i.state === 'same').length)
  let destination = $state<string | null>(null)
  let directory = $state('')
  export async function open(
    kind: Action,
    lib?: Library,
    file?: Doc,
    folderId: string | null = null,
    path = '',
  ) {
    destination = folderId
    directory = path
    if (busy) return
    library = lib
    doc = file
    action = kind
    files = []
    error = ''
    dragging = false
    suffix = file ? file.name.slice(file.name.lastIndexOf('.')) : ''
    name = file ? file.name.slice(0, -suffix.length) : kind === 'edit' && lib ? lib.name : ''
    description = lib?.description ?? ''
    await tick()
    modal.showModal()
    modal.querySelector<HTMLInputElement>('input[type=text]')?.select()
  }
  function explain(e: unknown) {
    switch (e instanceof Error ? e.message : '') {
      case '403':
        return t('没有此操作的权限。', 'Permission denied.')
      case '409':
        return t(
          '名称重复或内容已变更，请刷新后重试。',
          'Name conflict or stale data. Refresh and try again.',
        )
      case '413':
        return t('文件超过 64 MiB。', 'File exceeds 64 MiB.')
      case '422':
        return t('请选择非空的 UTF-8 文本文件。', 'Select a nonempty UTF-8 file.')
      case '400':
        return t('请检查名称、扩展名和长度。', 'Check the name, extension and length.')
      default:
        return t('未能确认操作结果，请刷新后检查。', 'Could not confirm the change. Refresh to check.')
    }
  }
  function add(list: FileList | null) {
    if (!list || busy) return
    for (const file of Array.from(list)) {
      if (files.some((i) => i.file.name === file.name)) {
        error = t('已跳过重复的文件名，请分批上传。', 'Duplicate names skipped. Upload them separately.')
        continue
      }
      const previous = docs.find((d) => d.folder_id === destination && d.name === file.name)?.latest_id
      files.push({ file, previous, state: 'waiting' })
    }
  }
  async function submit() {
    if (busy || (action === 'deleteLibrary' && name !== library?.name)) return
    busy = true
    error = ''
    try {
      if (action === 'create') {
        const result = await api<{ id: string }>('libraries', {
          name: name.trim(),
          description: description.trim(),
        })
        modal.close()
        await changed(result.id)
        return
      }
      if (!library) return
      const base = 'libraries/' + library.id
      if (action === 'upload') {
        for (const item of [...selected]) {
          item.state = 'uploading'
          const params = new URLSearchParams({ name: item.file.name })
          if (destination) params.set('folder_id', destination)
          if (item.previous) params.set('previous', item.previous)
          try {
            if (item.file.size > 64 * 1024 * 1024) throw new Error('413')
            if (!item.file.size) throw new Error('422')
            const result = await api<{ unchanged: boolean }>(base + '/documents?' + params, item.file)
            item.state = result.unchanged ? 'same' : 'done'
          } catch (e) {
            item.state = 'error'
            item.error = explain(e)
          }
        }
        if (added) await changed()
        return
      }
      if (action === 'edit') {
        await api(base, { name: name.trim(), description: description.trim() }, undefined, 'PATCH')
      } else if (action === 'deleteLibrary') {
        await api(base, { name, documents: library.documents }, undefined, 'DELETE')
      } else if (doc) {
        await api(
          base + '/documents/' + doc.id,
          {
            name: deleting ? doc.name : name.trim() + suffix,
            latest_id: doc.latest_id,
            folder_id: doc.folder_id,
          },
          undefined,
          deleting ? 'DELETE' : 'PATCH',
        )
      }
      modal.close()
      await changed()
    } catch (e) {
      error = explain(e)
    } finally {
      busy = false
    }
  }
</script>

<dialog
  class="manager"
  bind:this={modal}
  aria-labelledby="manage-title"
  oncancel={(e) => {
    if (busy) e.preventDefault()
  }}
>
  <div class="dialoghead">
    <h2 id="manage-title">{titles[action]}</h2>
    <button class="icon" disabled={busy} aria-label={t('关闭', 'Close')} onclick={() => modal.close()}>
      <X size={19} />
    </button>
  </div>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      void submit()
    }}
  >
    {#if action === 'upload'}
      <p class="destination">
        {t('上传至', 'Upload to')} <strong>{library?.name}{directory ? ' / ' + directory : ''}</strong>
      </p>
      <input
        hidden
        multiple
        type="file"
        accept=".md,.markdown,.json,.csv,.txt"
        bind:this={picker}
        onchange={(e) => {
          add(e.currentTarget.files)
          e.currentTarget.value = ''
        }}
      />
      {#if !finished}
        <button
          type="button"
          class="drop"
          class:dragging
          disabled={busy}
          onclick={() => picker?.click()}
          ondragover={(e) => {
            e.preventDefault()
            dragging = true
          }}
          ondragleave={() => (dragging = false)}
          ondrop={(e) => {
            e.preventDefault()
            dragging = false
            add(e.dataTransfer?.files ?? null)
          }}
        >
          <UploadCloud size={28} />
          <strong>{t('选择文件或拖放到这里', 'Choose files or drop them here')}</strong>
          <small>Markdown · TXT · JSON · CSV</small>
          <small>
            {t('支持多选，UTF-8 编码，每个文件最大 64 MiB', 'Select multiple UTF-8 files, up to 64 MiB each')}
          </small>
        </button>
      {/if}
      {#if files.some((i) => i.previous) && !finished}
        <p class="note">
          {t(
            '同名文件将生成新版本，内容相同会跳过。新版索引成功后自动生效。',
            'Changed files create a new version after indexing. Identical uploads are skipped.',
          )}
        </p>
      {/if}
      <div class="uploads">
        {#each files as item}
          <div class="uploadrow">
            <FileText size={17} />
            <div>
              <strong>{item.file.name}</strong>
              <small>
                {Math.ceil(item.file.size / 1024)} KiB
                {#if item.state === 'error'}<span class="danger">{item.error}</span>
                {:else if item.state === 'same'}
                  · {t('内容相同，已跳过', 'Unchanged, skipped')}
                {:else if item.state === 'done'}
                  · {t('已提交索引', 'Queued for indexing')}
                {:else if item.previous}
                  · {t('同名文件', 'Existing file')}{/if}
              </small>
            </div>
            {#if item.state === 'uploading'}<LoaderCircle class="spin" size={17} />
            {:else if item.state === 'done' || item.state === 'same'}<CheckCircle2
                color="var(--green)"
                size={17}
              />
            {:else}<button
                class="icon"
                type="button"
                disabled={busy}
                aria-label={t('移除 ', 'Remove ') + item.file.name}
                onclick={() => (files = files.filter((i) => i !== item))}
              >
                <X size={16} />
              </button>{/if}
          </div>
        {/each}
      </div>
      {#if finished}<p role="status" class="note">
          {t('上传处理完成。可在索引任务中查看进度。', 'Uploads processed. See Index jobs for progress.')}
        </p>{/if}
    {:else if deleting}
      <div class="remove-warning">
        <AlertCircle size={22} />
        <div>
          <strong>{doc?.name ?? library?.name}</strong>
          <p>
            {action === 'deleteFile'
              ? t(
                  '将永久删除文件及其全部版本、切片和索引任务，原有引用将失效。',
                  'This permanently removes all versions, chunks and jobs. Existing citations will stop working.',
                )
              : t(
                  '将永久删除此库及其中的 ' + library?.documents + ' 份文档、全部版本和索引。',
                  'This permanently deletes the library, its ' +
                    library?.documents +
                    ' documents, all versions and indexes.',
                )}
          </p>
        </div>
      </div>
      {#if action === 'deleteLibrary'}
        <label>
          {t('输入知识库名称以确认', 'Type the library name to confirm')}<input
            type="text"
            required
            autocomplete="off"
            bind:value={name}
          />
        </label>
      {/if}
    {:else}
      <label>
        {action === 'rename' ? t('文件名', 'File name') : t('知识库名称', 'Library name')}
        <span class="name-input">
          <input
            type="text"
            required
            maxlength="255"
            autocomplete="off"
            bind:value={name}
            placeholder={action === 'rename' ? '' : t('例如，产品手册', 'e.g. Product manuals')}
          />{#if action === 'rename'}<span>{suffix}</span>{/if}
        </span>
      </label>
      {#if action !== 'rename'}
        <label>
          {t('描述（可选）', 'Description (optional)')}<textarea
            rows="3"
            maxlength="1000"
            bind:value={description}
            placeholder={t('简要介绍知识库的内容和用途', 'Describe this library')}></textarea>
        </label>
      {/if}
    {/if}
    {#if error}<div class="warning" role="alert">{error}</div>{/if}
    <footer>
      {#if !finished}<button type="button" class="secondary" disabled={busy} onclick={() => modal.close()}>
          {t('取消', 'Cancel')}
        </button>{/if}
      {#if finished}
        <button type="button" class="primary" onclick={() => modal.close()}>{t('完成', 'Done')}</button>
      {:else}
        <button
          class="primary"
          class:destructive={deleting}
          disabled={busy ||
            (action === 'upload'
              ? !selected.length
              : action === 'deleteLibrary'
                ? name !== library?.name
                : action === 'deleteFile'
                  ? false
                  : !name.trim())}
        >
          {busy
            ? t('处理中…', 'Working…')
            : deleting
              ? t('确认删除', 'Delete')
              : action === 'upload'
                ? t('上传', 'Upload') + (selected.length ? ' (' + selected.length + ')' : '')
                : action === 'create'
                  ? t('创建', 'Create')
                  : t('保存', 'Save')}
        </button>
      {/if}
    </footer>
  </form>
</dialog>
