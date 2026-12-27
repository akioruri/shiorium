<script lang="ts">
  import { onMount, tick } from 'svelte'
  import {
    LayoutGrid,
    Files,
    Search,
    ListChecks,
    PanelLeft,
    ChevronRight,
    Languages,
    RefreshCw,
    ArrowRight,
    BookOpen,
    FileText,
    X,
    ChevronLeft,
    Layers,
    History,
    CheckCircle2,
    AlertCircle,
    Clock3,
    Laptop,
    FileJson,
    FileSpreadsheet,
    Hash,
    ArrowUpRight,
    CircleDot,
    Inbox,
    ArrowUpDown,
    FileCode,
    FolderOpen,
    Info,
    SearchCheck,
    Plus,
    Upload,
    Pencil,
    Trash2,
    Download,
    LibraryBig,
    Settings2,
    Folder,
    FolderPlus,
    FolderInput,
    ChevronDown,
  } from '@lucide/svelte'
  import DirectoryDialog from './DirectoryDialog.svelte'
  import { directoryIndex, moveDocument, type Directory } from './folders'
  import Manager from './Manager.svelte'
  import Artwork from './Artwork.svelte'
  import {
    api,
    download,
    type Library,
    type Doc,
    type Job,
    type Overview,
    type Mode,
    type Chunk,
    type Hit,
    type Results,
  } from './api'

  const pages = ['overview', 'documents', 'search', 'jobs', 'libraries'] as const
  type Page = (typeof pages)[number]
  const icons = [LayoutGrid, Files, Search, ListChecks, LibraryBig]
  const modes: Mode[] = ['hybrid', 'keyword', 'vector']
  const status: Record<string, [string, string]> = {
    pending: ['等待中', 'Pending'],
    parsing: ['解析中', 'Parsing'],
    chunking: ['切片中', 'Chunking'],
    embedding: ['向量化中', 'Embedding'],
    indexing: ['索引中', 'Indexing'],
    done: ['已完成', 'Completed'],
    failed: ['失败', 'Failed'],
    cancelled: ['已取消', 'Cancelled'],
  }
  let en = $state(localStorage.getItem('shiorium.lang') === 'en')
  const t = (cn: string, english: string) => (en ? english : cn)
  const labels = $derived([
    t('概览', 'Overview'),
    t('文档管理', 'Documents'),
    t('检索测试', 'Retrieval'),
    t('索引任务', 'Index jobs'),
    t('知识库管理', 'Libraries'),
  ])
  const modeNames = $derived({
    keyword: t('关键词', 'Keyword'),
    vector: t('向量', 'Vector'),
    hybrid: t('混合检索', 'Hybrid'),
  })
  let data = $state<Overview | null>(null)
  let manager: Manager
  let chosen = $state(localStorage.getItem('shiorium.kb') || '')
  const library = $derived(data?.libraries.find((l) => l.id === data?.id))
  let notice = $state('')
  let refreshSeq = 0
  let docs = $derived(data?.data.documents ?? [])
  let dirDialog: DirectoryDialog
  let directory = $state<Directory>(null)
  let folded = $state<string[]>([])
  const index = $derived(directoryIndex(data?.data.folders ?? [], docs))
  const ancestors = $derived(index.ancestors(directory))
  const tree = $derived(index.tree(new Set(folded)))
  const shownFolders = $derived(
    (index.children.get(directory) ?? []).filter((f) =>
      f.name.toLowerCase().includes(filter.trim().toLowerCase()),
    ),
  )
  const docsById = $derived(new Map(docs.map((d) => [d.id, d])))
  let draggingFile = $state<Doc>()
  let moving = $state(false)
  let moved = $state('')
  let movedTimer: ReturnType<typeof setTimeout>
  function navigate(id: Directory) {
    directory = id
    sessionStorage.setItem('shiorium.folder.' + chosen, id ?? '')
    const open = new Set(index.ancestors(id).map((f) => f.id))
    folded = folded.filter((f) => !open.has(f))
    filter = ''
    notice = ''
    moved = ''
    drawer = false
    if (page !== 'documents') void go('documents')
  }
  function dragFile(event: DragEvent, doc: Doc) {
    if (!event.dataTransfer || !library?.edit || moving) {
      event.preventDefault()
      return
    }
    draggingFile = doc
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('application/x-shiorium-document', doc.id)
  }
  async function dropFile(doc: Doc, to: Directory) {
    if (moving || doc.folder_id === to) return
    const libraryId = chosen
    const destination = index.path(to) || t('根目录', 'Root')
    moving = true
    notice = ''
    moved = ''
    try {
      await moveDocument(libraryId, doc, to)
      if (chosen !== libraryId) return
      await changed()
      if (chosen !== libraryId) return
      moved = t('已移动至 ', 'Moved to ') + destination
      clearTimeout(movedTimer)
      movedTimer = setTimeout(() => (moved = ''), 3200)
    } catch (e) {
      if (chosen === libraryId)
        notice =
          e instanceof Error && e.message === '409'
            ? t(
                '目标目录存在同名项目，或文件已变更。未移动文件。',
                'Name conflict or stale file. Nothing moved.',
              )
            : message(e)
    } finally {
      moving = false
    }
  }
  // Only internal drags with a document from the current library are accepted.
  function dropTarget(node: HTMLElement, target: Directory | undefined) {
    const canDrop = () =>
      target !== undefined && draggingFile && draggingFile.folder_id !== target && library?.edit
    const leave = () => node.classList.remove('drop-active')
    const over = (e: DragEvent) => {
      if (!canDrop()) return
      e.preventDefault()
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
      node.classList.add('drop-active')
    }
    const drop = (e: DragEvent) => {
      leave()
      if (
        !canDrop() ||
        !draggingFile ||
        target === undefined ||
        e.dataTransfer?.getData('application/x-shiorium-document') !== draggingFile.id
      )
        return
      e.preventDefault()
      const file = draggingFile
      draggingFile = undefined
      void dropFile(file, target)
    }
    node.addEventListener('dragover', over)
    node.addEventListener('dragleave', leave)
    node.addEventListener('drop', drop)
    return {
      update(value: Directory | undefined) {
        target = value
      },
      destroy() {
        node.removeEventListener('dragover', over)
        node.removeEventListener('dragleave', leave)
        node.removeEventListener('drop', drop)
      },
    }
  }
  async function selectLibrary(id: string) {
    drawer = false
    if (data?.id === id) {
      navigate(null)
      return
    }
    data = null
    directory = null
    folded = []
    moved = ''
    chosen = id
    filter = ''
    jobFilter = 'all'
    query = ''
    notice = ''
    resetResults()
    await go('documents')
    await refresh()
  }
  async function changed(id?: string) {
    if (id) {
      await selectLibrary(id)
      return
    }
    filter = ''
    await refresh()
  }
  async function getOriginal(d: Doc) {
    notice = ''
    try {
      await download(chosen, d)
    } catch (e) {
      notice = message(e)
    }
  }
  $effect(() => {
    if (!stats?.pending || loading || (page !== 'overview' && page !== 'documents' && page !== 'jobs')) return
    const timer = window.setTimeout(() => {
      void refresh(true)
    }, 1800)
    return () => clearTimeout(timer)
  })
  let jobs = $derived(data?.data.jobs ?? [])
  let stats = $derived(data?.data)
  const bytes = $derived(docs.reduce((n, d) => n + d.body_bytes, 0))
  const size = $derived(formatSize(bytes))
  function formatSize(bytes: number) {
    if (bytes < 1024) return [bytes, 'B']
    if (bytes < 1024 ** 2) return [(bytes / 1024).toFixed(1), 'KiB']
    return [(bytes / 1024 ** 2).toFixed(1), 'MiB']
  }
  function excerpt(body: string, term: string) {
    const text =
      body
        .replace(/^#{1,6}\s+.*$/gm, '')
        .replace(/^```.*$/gm, '')
        .trim() || body
    const index = text.toLowerCase().indexOf(term.toLowerCase())
    const start = Math.max(0, index - 55)
    const end = start + 220
    const snippet = (start ? '…' : '') + text.slice(start, end) + (text.length > end ? '…' : '')
    if (index < 0) return [snippet, '', '']
    const pos = index - start + (start ? 1 : 0)
    return [snippet.slice(0, pos), snippet.slice(pos, pos + term.length), snippet.slice(pos + term.length)]
  }
  let page = $state<Page>('overview')
  let collapsed = $state(false)
  let mobile = $state(false)
  let drawer = $state(false)
  let loading = $state(false)
  let error = $state('')
  let mode = $state<Mode>('hybrid')
  let query = $state('')
  let last = $state('')
  let result = $state<Results | null>(null)
  let searching = $state(false)
  let searchError = $state('')
  let filter = $state('')
  let jobFilter = $state('all')
  let ascending = $state(false)
  let searchInput = $state<HTMLInputElement>()
  let sheet: HTMLDialogElement
  let current = $state<Doc | null>(null)
  let job = $state<Job | null>(null)
  let parts = $state<Chunk[]>([])
  let offset = $state(0)
  let mark = $state('')
  let reading = $state(false)
  let readError = $state('')
  let readSeq = 0,
    searchSeq = 0
  const visibleDocs = $derived(
    docs
      .filter((d) => d.folder_id === directory && d.name.toLowerCase().includes(filter.trim().toLowerCase()))
      .sort((a, b) => (ascending ? 1 : -1) * (Date.parse(a.updated) - Date.parse(b.updated))),
  )
  const visibleJobs = $derived(
    jobs.filter(
      (j) =>
        jobFilter === 'all' ||
        (jobFilter === 'busy' ? !['done', 'failed', 'cancelled'].includes(j.state) : j.state === jobFilter),
    ),
  )
  const date = (value: string) =>
    new Intl.DateTimeFormat(en ? 'en-GB' : 'zh-CN', {
      month: '2-digit',
      day: '2-digit',
      year: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(new Date(value))
  function language() {
    en = !en
    localStorage.setItem('shiorium.lang', en ? 'en' : 'zh')
  }
  $effect(() => {
    document.documentElement.lang = en ? 'en' : 'zh-CN'
    document.title = labels[pages.indexOf(page)] + ' · Shiorium'
  })
  function message(e: unknown) {
    if (e instanceof Error && e.message === '403')
      return t('当前账号无权访问此知识库。', 'This account cannot access this library.')
    if (e instanceof Error && e.message === '404')
      return t(
        '文档版本已变更或不可用，请刷新列表。',
        'This version is no longer available. Refresh the list.',
      )
    return t(
      '无法读取数据，请检查本地服务和数据库连接。',
      'Could not load data. Check the local server and database.',
    )
  }
  async function refresh(silent = false) {
    const seq = ++refreshSeq
    if (!silent) {
      loading = true
      error = ''
      resetResults()
    }
    try {
      let value: Overview
      try {
        value = await api<Overview>('overview', undefined, chosen)
      } catch (e) {
        if (seq !== refreshSeq) return
        if (!chosen || !(e instanceof Error) || !['400', '403'].includes(e.message)) throw e
        value = await api<Overview>('overview')
      }
      if (seq !== refreshSeq) return
      if (chosen && value.id !== chosen) {
        resetResults()
        query = ''
        sheet?.close()
      }
      if (data?.id !== value.id) {
        directory = sessionStorage.getItem('shiorium.folder.' + value.id) || null
        folded = []
      }
      if (directory && !value.data.folders.some((f) => f.id === directory)) directory = null
      data = value
      chosen = value.id
      localStorage.setItem('shiorium.kb', chosen)
    } catch (e) {
      if (seq === refreshSeq) {
        data = null
        error = message(e)
        sheet?.close()
        resetResults()
      }
    } finally {
      if (seq === refreshSeq) loading = false
    }
    if (seq === refreshSeq && !silent && page === 'search' && query.trim() && data) await run()
  }
  function route() {
    const path = location.hash.slice(1) as Page
    page = pages.includes(path) ? path : 'overview'
    drawer = false
    notice = ''
    sheet?.close()
    window.scrollTo(0, 0)
  }
  async function go(next: Page) {
    if (next === 'documents') filter = ''
    if (next === 'jobs') jobFilter = 'all'
    location.hash = next
    route()
    if (next === 'search') {
      await tick()
      searchInput?.focus()
    }
  }
  function shortcut(e: KeyboardEvent) {
    if (e.key === 'Escape') drawer = false
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && !document.querySelector('dialog[open]')) {
      e.preventDefault()
      void go('search')
    }
  }
  onMount(() => {
    const media = matchMedia('(max-width: 800px)')
    const resize = () => {
      mobile = media.matches
      drawer = false
    }
    resize()
    media.addEventListener('change', resize)
    route()
    void refresh()
    return () => {
      clearTimeout(movedTimer)
      media.removeEventListener('change', resize)
    }
  })
  async function run(term = query) {
    query = term
    if (!query.trim()) return
    last = query.trim()
    const seq = ++searchSeq
    searching = true
    result = null
    searchError = ''
    try {
      const value = await api<Results>('search', { query: last, mode }, chosen)
      if (seq === searchSeq) result = value
    } catch (e) {
      if (seq === searchSeq) searchError = message(e)
    } finally {
      if (seq === searchSeq) searching = false
    }
  }
  function selectMode(m: Mode) {
    mode = m
    if (query.trim()) void run()
    else resetResults()
  }
  function resetResults() {
    searchSeq++
    result = null
    searching = false
    searchError = ''
  }
  async function read(doc: Doc, start = 0, highlight = '') {
    const seq = ++readSeq
    current = doc
    job = null
    offset = start
    mark = highlight
    parts = []
    readError = ''
    if (!sheet.open) sheet.showModal()
    if (!doc.version) {
      reading = false
      readError = t('暂无已发布的版本。', 'No published version.')
      return
    }
    reading = true
    try {
      const value = await api<Chunk[]>(
        'versions/' + doc.version + '/chunks?offset=' + start,
        undefined,
        chosen,
      )
      if (seq !== readSeq) return
      parts = value
    } catch (e) {
      if (seq === readSeq) readError = message(e)
    } finally {
      if (seq === readSeq) reading = false
    }
    await tick()
    if (seq === readSeq) {
      sheet.scrollTop = 0
      sheet.querySelector('.marked')?.scrollIntoView({ block: 'nearest' })
    }
  }
  function openHit(hit: Hit) {
    const doc = docs.find((d) => d.version === hit.version_id)
    if (doc) void read(doc, Math.floor(hit.ordinal / 12) * 12, hit.id)
    else searchError = t('版本已更新，请刷新。', 'New version available. Refresh the list.')
  }
  function details(item: Job) {
    job = item
    current = null
    sheet.showModal()
  }
</script>

<svelte:window onhashchange={route} onkeydown={shortcut} />

{#snippet badge(state: string, doc = false)}
  {@const Icon = state === 'done' ? CheckCircle2 : state === 'failed' ? AlertCircle : Clock3}
  <span class="badge" class:good={state === 'done'} class:bad={state === 'failed'}>
    <Icon size={14} />{doc && state === 'done'
      ? t('已索引', 'Indexed')
      : (status[state]?.[en ? 1 : 0] ?? state)}
  </span>
{/snippet}
{#snippet file(name: string)}
  {@const ext = name.split('.').at(-1)?.toLowerCase()}
  {@const Icon =
    ext === 'csv' ? FileSpreadsheet : ext === 'json' ? FileJson : ext === 'md' ? FileCode : FileText}
  <span class="file" data-ext={ext}><Icon size={19} /></span>
{/snippet}
{#snippet empty(text: string)}
  <div class="empty"><Inbox size={27} />{text}</div>
{/snippet}
{#snippet docCells(d: Doc)}
  <span class="filename">
    {@render file(d.name)}<span>
      {d.name}{#if page === 'overview' && d.folder_id}<small class="file-path">
          {index.path(d.folder_id)}
        </small>{/if}
    </span>
  </span>
  <span>{@render badge(d.state, true)}</span>
  <span class="number">{d.chunks}</span><span class="minor">{d.revision ? 'v' + d.revision : '—'}</span>
  <time datetime={d.updated}>{date(d.updated)}</time>
{/snippet}
{#snippet documentRows(rows: Doc[])}
  <div
    class="rows"
    class:editable={page === 'documents' && !!library && (library.edit || library.download || library.delete)}
  >
    <div class="docrow columns">
      <span>{t('文档名称', 'Document')}</span><span>{t('索引状态', 'Index status')}</span>
      <span>{t('切片数', 'Chunks')}</span><span>{t('版本', 'Version')}</span>
      {#if page === 'documents'}
        <button class="dateorder" onclick={() => (ascending = !ascending)}>
          {t('更新时间', 'Updated')}
          <ArrowUpDown size={13} />
        </button>
      {:else}<span>{t('更新时间', 'Updated')}</span>{/if}
      {#if page === 'documents' && library && (library.edit || library.download || library.delete)}<span
          class="toolslabel"
        >
          {t('操作', 'Actions')}
        </span>{/if}
    </div>
    {#if page === 'documents' && library}
      {#each shownFolders as f (f.id)}
        {@const total = (index.children.get(f.id)?.length ?? 0) + (index.counts.get(f.id) ?? 0)}
        <div class="folder-row row" use:dropTarget={f.id}>
          <button
            class="folder-enter"
            title={f.name}
            aria-label={t('进入文件夹 ', 'Open folder ') + f.name}
            onclick={() => navigate(f.id)}
          >
            <span class="filename">
              <span class="file folder-icon"><Folder size={20} /></span><span>{f.name}</span>
            </span>
            <small>{total} {t('项', 'items')}</small>
          </button>
          <div class="filetools">
            {#if library.edit}
              <button
                class="icon"
                title={t('重命名文件夹', 'Rename folder')}
                aria-label={t('重命名文件夹 ', 'Rename folder ') + f.name}
                onclick={() => dirDialog.open('rename', chosen, directory, f)}
              >
                <Pencil size={15} />
              </button>
            {/if}
            {#if library.delete}
              <button
                class="icon danger-hover"
                title={t('删除文件夹', 'Delete folder')}
                aria-label={t('删除文件夹 ', 'Delete folder ') + f.name}
                onclick={() => dirDialog.open('delete', chosen, directory, f)}
              >
                <Trash2 size={16} />
              </button>
            {/if}
          </div>
        </div>
      {/each}
    {/if}
    {#each rows as d (d.id)}
      {#if page === 'documents' && library && (library.edit || library.download || library.delete)}
        <div class="docrow row managed">
          <button
            class="openfile"
            onclick={() => read(d)}
            title={d.name}
            draggable={library.edit && !moving}
            class:dragging-file={draggingFile?.id === d.id}
            ondragstart={(e) => dragFile(e, d)}
            ondragend={() => (draggingFile = undefined)}
          >
            {@render docCells(d)}
          </button>
          <div class="filetools">
            {#if library.edit}
              <button
                class="icon"
                title={t('移动文件', 'Move file')}
                aria-label={t('移动 ', 'Move ') + d.name}
                onclick={() => dirDialog.open('move', chosen, directory, undefined, d)}
              >
                <FolderInput size={17} />
              </button>
            {/if}
            {#if library.download && d.version}
              <button
                class="icon"
                title={t('下载原件', 'Download')}
                aria-label={t('下载 ', 'Download ') + d.name}
                onclick={() => getOriginal(d)}
              >
                <Download size={16} />
              </button>
            {/if}
            {#if library.edit}<button
                class="icon"
                title={t('重命名', 'Rename')}
                aria-label={t('重命名 ', 'Rename ') + d.name}
                onclick={() => manager.open('rename', library, d)}
              >
                <Pencil size={15} />
              </button>{/if}
            {#if library.delete}<button
                class="icon danger-hover"
                title={t('删除文件', 'Delete file')}
                aria-label={t('删除 ', 'Delete ') + d.name}
                onclick={() => manager.open('deleteFile', library, d)}
              >
                <Trash2 size={16} />
              </button>{/if}
          </div>
        </div>
      {:else}
        <button class="docrow row" onclick={() => read(d)}>
          {@render docCells(d)}<ChevronRight size={16} />
        </button>
      {/if}
    {:else}
      {#if page !== 'documents' || !shownFolders.length}
        {@render empty(
          filter && page === 'documents'
            ? t('没有匹配的文件或文件夹', 'No matching items')
            : t('暂无文档', 'No documents yet.'),
        )}
      {/if}
    {/each}
  </div>
{/snippet}
{#snippet jobRows(rows: Job[])}
  <div class="rows">
    {#each rows as j (j.id)}
      <button class="jobrow row" onclick={() => details(j)}>
        <span class="filename">
          <span class="taskicon"><Layers size={17} /></span><span>
            {j.name}{#if docsById.get(j.document)?.folder_id}<small class="file-path">
                {index.path(docsById.get(j.document)?.folder_id ?? null)}
              </small>{/if}
          </span><small>v{j.revision}</small>
        </span>
        <span>{@render badge(j.state)}</span>
        <span class="minor">{j.processed} / {j.total} {t('切片', 'chunks')}</span>
        <time datetime={j.created_at}>{date(j.created_at)}</time><ChevronRight size={16} />
      </button>
    {:else}{@render empty(t('没有符合条件的任务', 'No matching jobs'))}{/each}
  </div>
{/snippet}

<div class="shell" class:collapsed={!mobile && collapsed} class:drawer>
  {#if drawer}<button
      class="backdrop"
      aria-label={t('关闭导航', 'Close navigation')}
      onclick={() => (drawer = false)}
    ></button>{/if}
  <aside inert={mobile ? !drawer : collapsed}>
    <div class="brand"><img src="/mark.svg" alt="" width="31" height="31" />Shiorium</div>
    <nav aria-label={t('主导航', 'Navigation')}>
      <p class="navtitle">{t('工作区', 'Workspace')}</p>
      {#each pages as id, i}
        {@const Icon = icons[i]}
        <button
          class="navlink"
          class:active={page === id}
          aria-current={page === id ? 'page' : undefined}
          onclick={() => go(id)}
        >
          <Icon size={18} />{labels[i]}
          {#if id === 'search'}<kbd>⌘ K</kbd>{/if}
        </button>
      {/each}
      {#if data}
        <div class="navtitle section">
          <span>{t('知识库', 'Libraries')}</span>
          {#if library?.create}<button
              class="icon"
              aria-label={t('新建知识库', 'New library')}
              title={t('新建知识库', 'New library')}
              onclick={() => {
                drawer = false
                void manager.open('create')
              }}
            >
              <Plus size={17} />
            </button>{/if}
        </div>
        {#each data.libraries as lib (lib.id)}
          <button
            class="navlink library"
            title={lib.name}
            class:chosen={lib.id === data.id}
            use:dropTarget={lib.id === data.id ? null : undefined}
            onclick={() => selectLibrary(lib.id)}
          >
            <BookOpen size={17} /><span>{lib.name}</span><small>{lib.documents}</small>
          </button>
          {#if lib.id === data.id && page === 'documents' && tree.length}
            <div class="folder-tree">
              {#each tree as node (node.folder.id)}
                {@const f = node.folder}
                <div
                  class="branch"
                  class:selected={directory === f.id}
                  use:dropTarget={f.id}
                  style:padding-left={Math.min(node.depth, 6) * 14 + 10 + 'px'}
                >
                  {#if node.hasChildren}
                    <button
                      class="twisty"
                      aria-expanded={!folded.includes(f.id)}
                      aria-label={t('展开或折叠 ', 'Toggle ') + f.name}
                      onclick={() =>
                        (folded = folded.includes(f.id)
                          ? folded.filter((id) => id !== f.id)
                          : [...folded, f.id])}
                    >
                      {#if folded.includes(f.id)}<ChevronRight size={14} />{:else}<ChevronDown
                          size={14}
                        />{/if}
                    </button>
                  {:else}<span class="twisty"></span>{/if}
                  <button
                    class="tree-link"
                    title={index.path(f.id)}
                    aria-current={directory === f.id ? 'location' : undefined}
                    onclick={() => navigate(f.id)}
                  >
                    {#if directory === f.id}<FolderOpen size={16} />{:else}<Folder size={16} />{/if}
                    <span>{f.name}</span>
                  </button>
                </div>
              {/each}
            </div>
          {/if}
        {/each}
      {/if}
    </nav>
    <div class="bottom">
      <div class="computer"><Laptop size={20} /></div>
      <div>
        <strong>{t('本地实验室', 'Local lab')}</strong><small>
          {t('离线向量', 'Offline vectors')}{data ? ' · ' + data.dimensions + t(' 维', 'D') : ''}
        </small>
      </div>
    </div>
  </aside>

  <div class="workspace" inert={drawer}>
    <header>
      <button
        class="icon"
        aria-label={t('切换侧栏', 'Toggle sidebar')}
        title={t('切换侧栏', 'Toggle sidebar')}
        aria-expanded={mobile ? drawer : !collapsed}
        onclick={() => (mobile ? (drawer = !drawer) : (collapsed = !collapsed))}
      >
        <PanelLeft size={18} />
      </button>
      <i></i><span class="trail">{t('工作区', 'Workspace')}<ChevronRight size={14} /></span>
      <strong>{labels[pages.indexOf(page)]}</strong>
      <div class="actions">
        <span class="connection" class:offline={error}>
          <b></b>{error
            ? t('未连接', 'Disconnected')
            : data
              ? t('服务正常', 'Connected')
              : t('连接中', 'Connecting')}
        </span>
        <i></i>
        <button
          class="icon"
          title={en ? '简体中文' : 'English'}
          aria-label={en ? '简体中文' : 'English'}
          onclick={language}
        >
          <Languages size={18} />
        </button>
        <button
          class="icon"
          title={t('刷新', 'Refresh')}
          aria-label={t('刷新', 'Refresh')}
          onclick={() => refresh()}
          disabled={loading}
        >
          <RefreshCw size={17} class={loading ? 'spin' : ''} />
        </button>
      </div>
    </header>
    <main>
      <div class="pagehead">
        <h1>{page === 'overview' ? t('知识库概览', 'Library overview') : labels[pages.indexOf(page)]}</h1>
        {#if page === 'overview'}
          <button class="primary" onclick={() => go('search')}>
            <Search size={16} />{t('检索知识库', 'Search library')}
          </button>
        {:else if page === 'libraries' && library?.create}
          <button class="primary" onclick={() => manager.open('create')}>
            <Plus size={17} />{t('新建知识库', 'New library')}
          </button>
        {:else if page === 'documents'}
          <div class="docbar">
            <label class="filter">
              <Search size={16} /><input
                type="search"
                aria-label={t('按文件名筛选', 'Filter by name')}
                placeholder={t('按文件名筛选', 'Filter by name')}
                bind:value={filter}
              />
            </label>
            {#if library?.upload}
              <button class="secondary" onclick={() => dirDialog.open('new', chosen, directory)}>
                <FolderPlus size={17} />{t('新建文件夹', 'New folder')}
              </button>
              <button
                class="primary"
                onclick={() => manager.open('upload', library, undefined, directory, index.path(directory))}
              >
                <Upload size={16} />{t('上传文件', 'Upload files')}
              </button>{/if}
          </div>
        {:else if page === 'jobs'}
          <select aria-label={t('任务状态', 'Job status')} bind:value={jobFilter}>
            <option value="all">{t('全部状态', 'All states')}</option>
            <option value="busy">{t('未完成', 'In progress')}</option>
            {#each ['done', 'failed', 'cancelled'] as key}<option value={key}>
                {status[key][en ? 1 : 0]}
              </option>{/each}
          </select>
        {/if}
      </div>
      {#if moved && page === 'documents'}<div class="moved" role="status">
          <CheckCircle2 size={16} />{moved}
        </div>{/if}
      {#if notice}<div class="warning" role="alert">{notice}</div>{/if}
      {#if error}
        <div class="panel empty" role="alert">
          <AlertCircle />{error}<button class="link" onclick={() => refresh()}>
            {t('重新连接', 'Retry')}
          </button>
        </div>
      {:else if !data || !stats}
        <div class="empty" role="status">{t('正在读取知识库…', 'Loading library…')}</div>
      {:else if page === 'overview'}
        <section class="hero">
          <Artwork />
          <div class="libtitle">
            <span><BookOpen size={20} /></span>
            <h2>{data.name}</h2>
          </div>
          <div class="metrics">
            {#each [[t('文档总数', 'Documents'), docs.length], [t('有效切片', 'Active chunks'), docs.reduce((n, d) => n + d.chunks, 0)], [t('文档版本', 'Versions'), stats.versions]] as metric}
              <div><strong>{metric[1].toLocaleString()}</strong><span>{metric[0]}</span></div>
            {/each}
            <div>
              <strong>{size[0]} <small>{size[1]}</small></strong><span>{t('切片文本', 'Chunk text')}</span>
            </div>
          </div>
        </section>
        <section class="panel">
          <div class="panelhead">
            <h2><Files />{t('最近文档', 'Recent documents')}</h2>
            <button class="link" onclick={() => go('documents')}>
              {t('查看全部', 'View all')}<ArrowRight size={15} />
            </button>
          </div>
          {@render documentRows(docs.slice(0, 5))}
        </section>
        <section class="panel">
          <div class="panelhead">
            <h2><ListChecks />{t('近期索引任务', 'Recent index jobs')}</h2>
            <button class="link" onclick={() => go('jobs')}>
              {t('查看全部', 'View all')}<ArrowRight size={15} />
            </button>
          </div>
          {@render jobRows(jobs.slice(0, 3))}
        </section>
      {:else if page === 'libraries'}
        <section class="panel">
          <div class="panelhead">
            <h2><LibraryBig />{t('全部知识库', 'All libraries')}</h2>
            <span class="minor">{data.libraries.length}</span>
          </div>
          {#each data.libraries as lib (lib.id)}
            <div class="librow">
              <button class="enter" onclick={() => selectLibrary(lib.id)}>
                <span class="libicon"><BookOpen size={21} /></span>
                <span>
                  <strong>{lib.name}</strong>
                  <small>
                    {lib.documents}
                    {t('份文档', 'documents')}{lib.is_default ? t(' · 默认实验库', ' · Default library') : ''}
                  </small>
                  {#if lib.description}<span class="description">{lib.description}</span>{/if}
                </span>
              </button>
              {#if lib.manage}
                <button
                  class="icon"
                  title={t('编辑知识库', 'Edit library')}
                  aria-label={t('编辑 ', 'Edit ') + lib.name}
                  onclick={() => manager.open('edit', lib)}
                >
                  <Pencil size={16} />
                </button>
                {#if !lib.is_default && lib.delete}
                  <button
                    class="icon danger-hover"
                    title={t('删除知识库', 'Delete library')}
                    aria-label={t('删除 ', 'Delete ') + lib.name}
                    onclick={() => manager.open('deleteLibrary', lib)}
                  >
                    <Trash2 size={17} />
                  </button>
                {/if}
              {/if}
              <button
                class="icon"
                title={t('进入知识库', 'Open library')}
                aria-label={t('进入 ', 'Open ') + lib.name}
                onclick={() => selectLibrary(lib.id)}
              >
                <ChevronRight size={18} />
              </button>
            </div>
          {/each}
        </section>
      {:else if page === 'documents'}
        <section class="panel">
          <div class="panelhead">
            <h2 class="folder">
              <FolderOpen /><button
                class="root-folder"
                use:dropTarget={null}
                onclick={() => navigate(null)}
                title={data.name}
              >
                {data.name}
              </button>
              {#if library?.manage}<button
                  class="icon"
                  title={t('编辑知识库', 'Edit library')}
                  aria-label={t('编辑知识库', 'Edit library')}
                  onclick={() => manager.open('edit', library)}
                >
                  <Settings2 size={16} />
                </button>{/if}
            </h2>
            <span class="minor">
              {shownFolders.length
                ? shownFolders.length + t(' 个文件夹 · ', ' folders · ')
                : ''}{visibleDocs.length}
              {t('份文档', 'documents')}
            </span>
          </div>
          {#if directory}
            <nav class="crumbs" aria-label={t('当前位置', 'Folder path')}>
              <button onclick={() => navigate(null)} use:dropTarget={null}>{t('根目录', 'Root')}</button>
              {#each ancestors as f (f.id)}
                <ChevronRight size={13} />
                <button
                  aria-current={directory === f.id ? 'location' : undefined}
                  use:dropTarget={f.id}
                  onclick={() => navigate(f.id)}
                >
                  {f.name}
                </button>
              {/each}
            </nav>
          {/if}
          {@render documentRows(visibleDocs)}
        </section>
      {:else if page === 'jobs'}
        <section class="panel">
          <div class="panelhead">
            <h2><ListChecks />{t('任务记录', 'Job history')}</h2>
            <span class="minor">
              {stats.pending}
              {t('未完成', 'in progress')} · {stats.failed}
              {t('失败', 'failed')}
            </span>
          </div>
          {@render jobRows(visibleJobs)}
        </section>
        {#if jobs.length === 100}<small>{t('仅显示最近 100 条任务', 'Showing the last 100 jobs')}</small>{/if}
      {:else}
        <form
          class="panel searchpanel"
          onsubmit={(e) => {
            e.preventDefault()
            void run()
          }}
        >
          <div class="modes">
            {#each modes as m}
              <button type="button" aria-pressed={mode === m} onclick={() => selectMode(m)}>
                {modeNames[m]}
              </button>
            {/each}
          </div>
          <div class="searchline">
            <label class="filter">
              <Search size={19} /><input
                type="search"
                required
                maxlength="1024"
                bind:this={searchInput}
                bind:value={query}
                oninput={(e) => {
                  if (!e.currentTarget.value.trim()) resetResults()
                }}
                aria-label={t('检索知识库', 'Search library')}
                placeholder={t('输入问题、关键词或字段名', 'Question, keyword or field name')}
              />
            </label>
            <button class="primary" disabled={searching || !query.trim()}>
              {searching ? t('检索中', 'Searching') : t('检索', 'Search')}
            </button>
          </div>
          <div class="hint">
            <Info size={15} />{t(
              '当前使用离线测试向量，排序仅供本地功能验证。',
              'Synthetic vectors are for local testing only.',
            )}
          </div>
        </form>
        {#if docs.some((d) => d.compatible === false)}<div class="warning">
            {t(
              '部分文档使用其他模型，需要重建索引才能参与向量检索。',
              'Some documents need reindexing with the current model.',
            )}
          </div>{/if}
        {#if searchError}<div role="alert" class="warning">{searchError}</div>
        {:else if result}
          <div class="summary" aria-live="polite">
            <strong>{last}</strong> · {result.hits.results.length}
            {t('条结果', 'results')} · {modeNames[result.hits.actual]} · {result.elapsed.toFixed(1)} ms
          </div>
          {#if result.hits.warning}<div class="warning">
              {t('向量服务不可用，仅返回关键词结果。', 'Vector service unavailable. Keyword results only.')}
            </div>{/if}
          {#each result.hits.results as hit, i}
            {@const preview = excerpt(hit.body, last)}
            <button class="panel hit" onclick={() => openHit(hit)}>
              <span class="hittitle"><small>#{i + 1}</small>{hit.name}<ArrowUpRight size={17} /></span>
              <span class="path">
                {#if docsById.get(hit.document_id)?.folder_id}{index.path(
                    docsById.get(hit.document_id)?.folder_id ?? null,
                  )} ·
                {/if}{hit.section.join('  /  ') || t('正文', 'Body')}
              </span>
              <span class="excerpt">
                {preview[0]}{#if preview[1]}<mark>{preview[1]}</mark>{/if}{preview[2]}
              </span>
              <span class="ranks">
                {t('排序得分', 'Ranking score')}
                {hit.score.toFixed(5)} · {t('关键词排名', 'Keyword rank')}
                {hit.keyword_rank ?? '—'} · {t('向量排名', 'Vector rank')}
                {hit.vector_rank ?? '—'}
                {#if hit.cosine_similarity != null}
                  · {t('余弦相似度', 'Cosine similarity')} {hit.cosine_similarity.toFixed(4)}{/if}
              </span>
            </button>
          {:else}{@render empty(t('没有找到相关片段', 'No matching chunks'))}{/each}
        {:else if !searching}
          <div class="examples">
            <SearchCheck size={22} />
            <h2>{t('试试这些查询', 'Example queries')}</h2>
            {#each ['ITEM_CODE', '审批流程', 'ITEM_CODE_EXT'] as term}
              <button onclick={() => run(term)}>{term}<ArrowUpRight size={15} /></button>
            {/each}
          </div>
        {/if}
      {/if}
    </main>
  </div>
</div>

<dialog
  bind:this={sheet}
  aria-labelledby="dialog-name"
  onclose={() => {
    readSeq++
    current = null
    job = null
    parts = []
    reading = false
  }}
>
  <div class="dialoghead">
    <h2 id="dialog-name">{@render file((current ?? job)?.name ?? '')}{(current ?? job)?.name}</h2>
    <button class="icon" aria-label={t('关闭', 'Close')} onclick={() => sheet.close()}>
      <X size={19} />
    </button>
  </div>
  {#if current}
    {@const doc = current}
    {#if doc.folder_id}<small class="file-path">{index.path(doc.folder_id)}</small>{/if}
    <div class="subhead">
      <Layers size={15} />{t('当前生效版本', 'Published')}
      {doc.revision ? 'v' + doc.revision : '—'} · {doc.chunks}
      {t('个切片', doc.chunks === 1 ? 'chunk' : 'chunks')}
    </div>
    {#if doc.version && doc.latest_revision !== doc.revision}<div class="warning">
        {t('新版尚未发布，当前展示上一生效版本。', 'Showing the previous published version.')}
      </div>{/if}
    {#if reading}<div class="empty">{t('读取中…', 'Loading…')}</div>
    {:else if readError}<div class="warning">{readError}</div>
    {:else}
      {#each parts as chunk}
        <article class:marked={chunk.id === mark}>
          <div class="chunkhead">
            <span>
              <Hash size={14} />{chunk.ordinal + 1} · {chunk.section.join(' / ') || t('正文', 'Body')}
            </span><small>{chunk.tokens} tokens</small>
          </div>
          <pre>{chunk.body}</pre>
        </article>
      {/each}
      {#if doc.chunks > 12}<div class="pager">
          <button
            class="icon"
            disabled={!offset}
            aria-label={t('上一页', 'Previous')}
            onclick={() => read(doc, offset - 12)}
          >
            <ChevronLeft />
          </button>
          {offset + 1}–{offset + parts.length} / {doc.chunks}
          <button
            class="icon"
            disabled={offset + parts.length >= doc.chunks}
            aria-label={t('下一页', 'Next')}
            onclick={() => read(doc, offset + 12)}
          >
            <ChevronRight />
          </button>
        </div>{/if}
    {/if}
  {:else if job}
    <div class="subhead"><History size={16} />{t('索引任务', 'Index job')} · v{job.revision}</div>
    <dl>
      <dt>{t('任务状态', 'Status')}</dt>
      <dd>{@render badge(job.state)}</dd>
      <dt>{t('创建时间', 'Created')}</dt>
      <dd>{date(job.created_at)}</dd>
      <dt>{t('切片进度', 'Chunks processed')}</dt>
      <dd>{job.processed} / {job.total}</dd>
      <dt>{t('执行次数', 'Attempts')}</dt>
      <dd>{job.attempts}</dd>
      <dt>{t('版本 ID', 'Version ID')}</dt>
      <dd>{job.id}</dd>
      {#if job.error_code}<dt>{t('错误', 'Error')}</dt>
        <dd>{job.error_code}</dd>{/if}
    </dl>
    {@const doc = docs.find((d) => d.id === job?.document)}
    {#if doc?.version}<button class="link open-doc" onclick={() => read(doc)}>
        <CircleDot size={16} />{t('查看当前生效版本', 'View published version')} · v{doc.revision}<ArrowRight
          size={16}
        />
      </button>{/if}
  {/if}
</dialog>

<Manager bind:this={manager} {t} {docs} {changed} />

<DirectoryDialog bind:this={dirDialog} {t} {index} {changed} />
