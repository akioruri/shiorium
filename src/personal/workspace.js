import {
  api,
  write,
  fileResponse,
  startLogin,
  locationFor,
  citation,
} from "./session.js";
import { editorActions } from "./editor.js";
import { uploadActions } from "./uploads.js";
import { settingsActions } from "./settings.js";
const $ = (id) => document.getElementById(id),
  value = (id) => $(id).value;
let item = {},
  libraries = [],
  writable = false,
  models = [];

let statusTimer;
function notify(text) {
  clearTimeout(statusTimer);
  $("status").textContent = text;
  statusTimer = setTimeout(() => ($("status").textContent = ""), 5500);
}
const error = (e) => {
  const errors = {
    "input: version conflict": "当前版本已更新，请先复制修改后重新打开资料。",
    "input: unavailable or stale": "此版本已过期或不可用，请从列表重新打开。",
    "input: invalid content": "文件内容不符合格式要求，请检查编码或语法。",
    "input: missing text": "请填写必填项。",
    "input: invalid link": "关联资料无效，请选择本库中的有效资料。",
    "input: verify sources, dependencies and matching model settings":
      "请检查原文版本、跨库依赖和生成模型是否一致。",
    "input: duplicate references": "请移除重复的引用。",
    "input: invalid references": "请检查资料 ID 是否有效。",
    "input: cyclic or unavailable dependency": "依赖不可用或存在循环引用。",
    "input: knowledge:write required": "当前令牌没有写入权限。",
    "input: permission denied": "你没有此项操作权限。",
    "operation failed": "操作失败，请检查权限和资料状态。",
    "Failed to fetch": "无法连接服务，请稍后重试。",
  };
  notify(errors[e.message] || e.message.replace(/^input: /, ""));
};
const guard = (f) => async (e) => {
  try {
    $("status").textContent = "";
    await f(e);
  } catch (err) {
    error(err);
  }
};
function on(id, f, event = "click") {
  $(id).addEventListener(event, guard(f));
}
const icons = {
  scan: "M3 8V4h5m8 0h5v4m0 8v4h-5m-8 0H3v-4M7 9h10M7 12h10M7 15h6",
  storage:
    "M4 6a8 3 0 1 0 16 0 8 3 0 1 0-16 0V18a8 3 0 0 0 16 0V6M4 12a8 3 0 0 0 16 0",
  nodes:
    "M8 12h8M6 10l5-5m2 14 5-5M8 12a3 3 0 1 0-6 0 3 3 0 1 0 6 0M22 12a3 3 0 1 0-6 0 3 3 0 1 0 6 0M15 4a2 2 0 1 0-4 0 2 2 0 1 0 4 0M13 20a2 2 0 1 0-4 0 2 2 0 1 0 4 0",
  chat: "M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H9l-6 3V6a2 2 0 0 1 2-2ZM7 9h10M7 13h6",
  right: "M9 6l6 6-6 6",
  down: "m6 9 6 6 6-6",
  back: "M20 12H4m7-7-7 7 7 7",
  forward: "M4 12h16m-7-7 7 7-7 7",
  panel: "M3 5q0-2 2-2h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2ZM9 3v18",
  plus: "M5 12h14M12 5v14",
  close: "M6 6l12 12M6 18 18 6",
  stack: "m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5",
  user: "M8 8a4 4 0 1 0 8 0 4 4 0 1 0-8 0M4 21v-2q0-5 8-5t8 5v2",
  trash: "M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7",
  home: "M3 10l9-7 9 7v10H3ZM10 20v-6h4v6",
  sort: "M4 7l3-3 3 3M7 4v16m7-3 3 3 3-3M17 20V4",
  grid: "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
  dots: "M5 12h.1M12 12h.1M19 12h.1",
  book: "M5 18V5q0-2 2-2h12v18H7a2 2 0 1 1 0-4h12M9 7h6",
  slides: "M3 4H21V17H3ZM12 17V21m-4 0h8M7 9h10M7 12h5",
  image: "M3 4h18v16H3zM3 16l6-6 6 6 3-3 3 3M16 8h.1",
  file: "M14 3H5v18h14V8zM14 3v6h5M9 13h6m-6 4h4",
  csv: "M3 4h18v16H3ZM3 9h18M3 14h18M9 9v11",
  code: "m7 7-5 5 5 5m10-10 5 5-5 5M14 4l-4 16",
  download: "M12 3v13m-5-5 5 5 5-5M4 16v5h16v-5",
  copy: "M8 8h13v13H8ZM4 16H3V3h13v1",
  edit: "M16 4l4 4M3 21l5-1L21 7a3 3 0 0 0-4-4L4 16z",

  search: "M21 21l-5-5 M18 10A8 8 0 1 1 2 10a8 8 0 1 1 16 0",
  doc: "M14 3H5v18h14V8z M14 3v6h5 M8 14h8m-4-4v8",
  wiki: "M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14",
  up: "M12 16V3m-5 5 5-5 5 5M4 15v6h16v-6",
  inbox: "M3 14l4-10h10l4 10v6H3z M3 14h5l2 3h4l2-3h5",
  settings: "M3 6h18M3 12h18M3 18h18M8 4v4m8 2v4m-7 2v4",
  exit: "M10 3H4v18h6m-1-9h12m-4-4 4 4-4 4",
  menu: "M3 5h18M3 12h18M3 19h18",
  focus: "M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6",
  history: "M3 11a9 9 0 1 1 2 7 M3 4v7h6m3-4v6l4 2",
  save: "M4 12l5 5L20 6",
  tag: "M3 3h9l10 10-9 9L3 12z M8 8h.1",
  list: "M8 6h13M8 12h13M8 18h13M3 6h.5M3 12h.5M3 18h.5",
};
function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  for (const [key, val] of Object.entries({
    viewBox: "0 0 24 24",
    class: "icon",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.7",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
  }))
    svg.setAttribute(key, val);
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", icons[name]);
  svg.append(path);
  return svg;
}
document
  .querySelectorAll("[data-icon]")
  .forEach((el) => el.prepend(icon(el.dataset.icon)));
const split = (id) =>
  value(id)
    .split(/[,，]/)
    .map((x) => x.trim())
    .filter(Boolean);
const fields = ["title", "tags", "body", "sources", "links", "tagMode"];
on(
  "tags",
  () => {
    if (item.kind === "document") $("tagMode").value = "manual";
  },
  "input",
);
on(
  "tagMode",
  () => {
    if (value("tagMode") === "auto")
      notify("保存时会根据标题和正文重新提取标签。");
    stats();
  },
  "change",
);
let saved = "";
const snapshot = () => JSON.stringify(fields.map(value));
const changed = () => editing && saved !== "" && saved !== snapshot();
const discard = () => !changed() || confirm("当前修改尚未保存，确定要放弃吗？");
function stats() {
  $("count").textContent =
    Array.from(value("body")).length.toLocaleString() + " 字";
  $("state").textContent = changed()
    ? "尚未保存"
    : item.id
      ? "已保存"
      : "新建草稿";
}
for (const id of fields) $(id).addEventListener("input", stats);
window.addEventListener("beforeunload", (e) => {
  if (changed() || edits.size) {
    e.preventDefault();
    e.returnValue = true;
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") drawer(false);
  if (
    (e.metaKey || e.ctrlKey) &&
    e.key.toLowerCase() === "s" &&
    editing &&
    !$("app").hidden &&
    !$("panel").open
  ) {
    e.preventDefault();
    $("save").click();
  }
});
document.querySelectorAll("[data-mark]").forEach(
  (el) =>
    (el.onclick = () => {
      const t = $("body"),
        m = el.dataset.mark,
        a = t.selectionStart,
        b = t.selectionEnd;
      const line = m.endsWith(" "),
        start = line ? t.value.lastIndexOf("\n", a - 1) + 1 : a;
      const selected = t.value.slice(start, b);
      t.setRangeText(m + selected + (line ? "" : m), start, b);
      t.focus();
      t.setSelectionRange(a + m.length, b + m.length);
      stats();
    }),
);

const el = (tag, cls, text) => {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
};
function action(label, glyph, fn, cls = "") {
  const b = el("button", cls);
  b.type = "button";
  b.title = label;
  b.setAttribute("aria-label", label);
  if (glyph) b.append(icon(glyph));
  if (!cls.includes("icon-btn")) b.append(label);
  b.onclick = guard(fn);
  return b;
}
const byId = (id) => libraries.find((l) => l.id === id);
const libSize = (l) => l.documents + l.pages;
const dateLabel = (t) =>
  new Date(t)
    .toLocaleString("zh-CN", {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    })
    .replaceAll("/", "-");
const sizeLabel = (n) =>
  n < 1024
    ? n + " B"
    : n < 1048576
      ? (n / 1024).toFixed(1) + " KB"
      : (n / 1048576).toFixed(1) + " MB";
const media = matchMedia("(max-width:910px)");
let view = localStorage.getItem("sh-view") === "cards" ? "cards" : "rows";
let editRevision,
  editing = false,
  activeKB = "",
  tagFilter,
  kind = "",
  sort = "",
  offset = 0,
  seq = 0,
  openSeq = 0,
  searchTimer,
  libraryTarget,
  submitting = false;
const popup = $("popup");
function closePopup() {
  popup.hidden = true;
  popup.replaceChildren();
}
function actions(anchor, choices) {
  if (!popup.hidden && popup.anchor === anchor) {
    closePopup();
    return;
  }
  closePopup();
  popup.anchor = anchor;
  for (const [title, glyph, fn, cls] of choices.filter(Boolean))
    popup.append(
      action(
        title,
        glyph,
        () => {
          closePopup();
          return fn();
        },
        cls,
      ),
    );
  if (!popup.childElementCount) return;
  popup.hidden = false;
  const r = anchor.getBoundingClientRect();
  popup.style.left =
    Math.max(
      8,
      Math.min(r.right - popup.offsetWidth, innerWidth - popup.offsetWidth - 8),
    ) + "px";
  popup.style.top =
    Math.max(
      8,
      r.bottom + popup.offsetHeight + 8 > innerHeight
        ? r.top - popup.offsetHeight - 5
        : r.bottom + 5,
    ) + "px";
  popup.firstElementChild?.focus({ preventScroll: true });
}
document.addEventListener("pointerdown", (e) => {
  if (!popup.contains(e.target) && !popup.anchor?.contains(e.target))
    closePopup();
});
window.addEventListener("resize", closePopup);
$("scroll").addEventListener("scroll", closePopup);
document.querySelector("aside").addEventListener("scroll", closePopup);
function drawer(open) {
  $("app").classList.toggle("open", open);
}
on("menu", () =>
  media.matches ? drawer(true) : $("app").classList.remove("focused"),
);
on("collapse", () =>
  media.matches ? drawer(false) : $("app").classList.add("focused"),
);
on("scrim", () => drawer(false));
on("focus", () => $("app").classList.toggle("focused"));
function showPanel(id, title) {
  closePopup();
  drawer(false);
  $("returnParse").hidden = true;
  clearTimeout(statusTimer);
  $("status").textContent = "";
  for (const child of $("panelBody").children) child.hidden = child.id !== id;
  $("heading").textContent = title;
  $("panel").insertBefore($("status"), $("panelBody"));
  if (!$("panel").open) $("panel").showModal();
  $("panel").scrollTop = 0;
}
function closePanel() {
  if (!submitting && ($("reviews").hidden || discardReview()))
    $("panel").close();
}
on("close", closePanel);
on("keep", closePanel);
$("panel").addEventListener("cancel", (e) => {
  if (submitting || (!$("reviews").hidden && !discardReview()))
    e.preventDefault();
});
$("panel").addEventListener("close", () => {
  if (!$("panel").open) document.body.prepend($("status"));
});
async function exclusive(fn) {
  if (submitting) return;
  submitting = true;
  $("panelBody").inert = $("close").disabled = true;
  try {
    await fn();
  } finally {
    submitting = false;
    $("panelBody").inert = $("close").disabled = false;
  }
}
function chooseKB(id, preferred, choices = libraries) {
  const dest = $(id);
  dest.replaceChildren(...choices.map((l) => new Option(l.title, l.id)));
  if (choices.some((l) => l.id === preferred)) dest.value = preferred;
  dest.hidden = !choices.length;
}
function fileIcon(r) {
  let ext =
    r.kind === "wiki" ? "wiki" : (r.title || "").split(".").pop().toLowerCase();
  ext = r.format || r.file?.format || ext;
  if (ext === "markdown") ext = "md";
  if (["doc", "docx", "odt", "rtf"].includes(ext)) ext = "word";
  if (["xls", "xlsx", "ods"].includes(ext)) ext = "excel";
  if (["ppt", "pptx", "odp"].includes(ext)) ext = "slides";
  if (["png", "jpg", "jpeg", "webp"].includes(ext)) ext = "image";
  const glyph = {
    pdf: "file",
    word: "doc",
    excel: "csv",
    slides: "slides",
    image: "image",
    md: "file",
    csv: "csv",
    json: "code",
    wiki: "wiki",
  }[ext];
  const badge = el(
    "span",
    "filetype " + (typeof glyph === "string" ? ext : "txt"),
  );
  badge.append(icon(typeof glyph === "string" ? glyph : "file"));
  return badge;
}
function badgeList(r) {
  const group = el("div", "badges");
  if (r.disputed) group.append(el("span", "badge warn", "待裁定"));
  if (r.decided)
    group.append(el("span", "badge", r.preferred ? "裁定优先" : "已裁定"));
  for (const tag of r.tags) {
    const documentTag = r.kind === "document";
    const b = el(documentTag ? "button" : "span", "badge", tag);
    b.title = documentTag ? "打开标签 Wiki · " + tag : tag;
    if (documentTag) {
      b.type = "button";
      b.onclick = guard(async () => {
        const page = await api("tag_page", { kb: r.kb, tag });
        if (page.id) await openItem(page.id);
        else await openTopics(tag, r.kb);
      });
    }
    group.append(b);
  }
  group.title = r.tags.join(" · ");
  return group;
}
let topics = [];
const stateLabel = { queued: "排队中", review: "待审核", failed: "生成失败" };
function renderTopics() {
  const q = value("topicQuery").trim().toLowerCase();
  const matches = topics.filter((r) =>
    [r.tag || "未标记", byId(r.kb)?.title || ""].some((x) =>
      x.toLowerCase().includes(q),
    ),
  );
  $("topicStats").textContent = matches.length
    ? matches.length + " 组 · 选择标签看原文，选择 Wiki 看汇总"
    : q
      ? "没有匹配的标签或知识库"
      : "上传或新建文档后，标签会出现在这里。";
  $("topicList").replaceChildren();
  for (const r of matches) {
    const line = el("div", "line");
    const label = r.tag || "未标记";
    const docs = action(
      label,
      null,
      async () => {
        if (!discard()) return;
        closePanel();
        tagFilter = r.tag;
        kind = "document";
        $("query").value = "";
        offset = 0;
        await browse(r.kb, true, true);
      },
      "topicName",
    );
    docs.append(
      el(
        "small",
        "",
        (byId(r.kb)?.title || "") +
          " · " +
          r.documents +
          " 份原文" +
          (r.page && r.published_documents !== r.documents
            ? " · 已发布页收录 " + r.published_documents + " 份"
            : ""),
      ),
    );
    line.append(docs);
    if (r.page)
      line.append(
        action("打开 Wiki", null, async () => {
          if (!discard()) return;
          closePanel();
          await openItem(r.page);
        }),
      );
    if (r.state && !writable) line.append(el("small", "", stateLabel[r.state]));
    else if (r.state)
      line.append(
        action(stateLabel[r.state], null, () =>
          openInbox(r.kb, r.state === "queued" ? "queued" : "work"),
        ),
      );
    else if (r.tag && byId(r.kb)?.manage)
      line.append(
        action(r.page ? "重建" : "生成 Wiki", null, () =>
          exclusive(async () => {
            const l = byId(r.kb);
            if (
              l.generator &&
              !confirm(
                "将向 " +
                  l.generator +
                  " 发送「" +
                  label +
                  "」下 " +
                  r.documents +
                  " 份原文的节选，可能产生费用。继续吗？",
              )
            )
              return;
            await write("rebuild_topic", {
              kb: r.kb,
              tag: r.tag,
              settings_revision: byId(r.kb)?.settings_revision,
            });
            await syncLibraries();
            await loadTopics();
            notify("已安排整理「" + label + "」");
          }),
        ),
      );
    $("topicList").append(line);
  }
}
let topicRequest = 0,
  topicKB = "";
async function loadTopics() {
  const request = ++topicRequest;
  const data = await api("list_topics", { kb: topicKB || undefined });
  if (request !== topicRequest) return;
  topics = data.results;
  renderTopics();
}
async function openTopics(query = "", kb = activeKB) {
  topicKB = kb;
  $("topicQuery").value = query;
  topics = [];
  $("topicList").replaceChildren();
  $("topicStats").textContent = "正在读取…";
  showPanel("topicPanel", (byId(topicKB)?.title || "全部资料") + " · 标签目录");
  await loadTopics();
}
on("topics", () => openTopics());
on("topicQuery", renderTopics, "input");
function showScope() {
  const l = byId(activeKB);
  const scope = l ? [l] : libraries;
  const pending = scope.reduce((n, x) => n + x.queued, 0);
  const attention = scope.reduce((n, x) => n + x.attention + x.repairs, 0);
  const count = libraries.reduce((n, x) => n + x.attention + x.repairs, 0);
  $("attention").textContent = count || "";
  $("clearTag").hidden = tagFilter === undefined;
  $("clearTag").replaceChildren(
    icon("close"),
    tagFilter === undefined ? "" : tagFilter ? "标签 · " + tagFilter : "未标记",
  );
  $("pendingWiki").hidden = !(pending || attention);
  $("pendingWiki").textContent = [
    attention && attention + " 项待处理",
    pending && pending + " 项排队中",
  ]
    .filter(Boolean)
    .join(" · ");
  $("scopeBar").hidden = $("clearTag").hidden && $("pendingWiki").hidden;
}
on("clearTag", () => {
  tagFilter = undefined;
  return search();
});
on("pendingWiki", () => {
  const l =
    byId(activeKB) ||
    libraries.find((x) => x.attention || x.repairs) ||
    libraries.find((x) => x.queued);
  return openInbox(
    l?.id,
    l?.attention ? "work" : l?.repairs ? "repair" : "queued",
  );
});

function navigation() {
  $("everything").classList.toggle("selected", !activeKB);
  $("libraries").replaceChildren();
  for (const [idx, l] of libraries.entries()) {
    const line = el("div", "library" + (l.id === activeKB ? " selected" : ""));
    line.style.setProperty(
      "--book",
      ["#655edc", "#278d80", "#cf853c", "#437ec9", "#ac679d"][idx % 5],
    );
    const b = action(l.title, "book", () => browse(l.id));
    b.lastChild.remove();
    b.append(el("span", "", l.title), el("small", "", libSize(l)));
    line.append(b);
    if (l.manage) {
      const more = action(
        "管理 " + l.title,
        "dots",
        () => libraryMenu(more, l),
        "icon-btn",
      );
      line.append(more);
    }
    $("libraries").append(line);
  }
  const lib = byId(activeKB);
  $("crumb").textContent = $("headingName").textContent =
    lib?.title || "全部资料";
  $("description").textContent = lib?.description || "";
  $("prefs").hidden = $("parseShortcut").hidden = !lib?.manage;
  $("parseLabel").textContent = lib?.ocr_service
    ? "增强解析"
    : lib?.ocr_mode === "native"
      ? "原生解析"
      : "本地 OCR";
  $("system").hidden =
    $("newkb").hidden =
    $("new").hidden =
    $("upload").hidden =
      !writable;
  $("upload").disabled = lib ? !lib.upload : !libraries.some((l) => l.upload);
  $("inbox").disabled = !libraries.length;
  const docs = lib?.documents ?? libraries.reduce((n, l) => n + l.documents, 0);
  const pages = lib?.pages ?? libraries.reduce((n, l) => n + l.pages, 0);
  $("total").textContent = docs + pages;
  $("docs").textContent = docs;
  $("pages").textContent = pages;
  $("new").disabled = false;
  showScope();
}
let libraryTimer,
  libraryRequest = 0;
async function syncLibraries() {
  const request = ++libraryRequest;
  clearTimeout(libraryTimer);
  const data = await api("list_knowledge_bases");
  if (request !== libraryRequest) return;
  libraries = data.results;
  writable = data.write;
  $("identity").textContent =
    ($("local").hidden ? "Logto 登录" : "本地账户") +
    (writable ? "" : " · 只读");
  models = data.models;
  if (activeKB && !byId(activeKB)) {
    activeKB = "";
    tagFilter = undefined;
  }
  navigation();
  if (libraries.some((l) => l.queued > 0)) {
    libraryTimer = setTimeout(async () => {
      try {
        if ($("app").hidden || request !== libraryRequest) return;
        const before = libraries;
        await syncLibraries();
        if (request + 1 === libraryRequest && $("panel").open) {
          if (!$("topicPanel").hidden) await loadTopics();
          if (!$("reviews").hidden && reviewGroup === "queued") await queue();
        }
        if (
          request + 1 !== libraryRequest ||
          $("browse").hidden ||
          kind === "document"
        )
          return;
        const updated = before.some(
          (l) =>
            (!activeKB || l.id === activeKB) && l.queued !== byId(l.id)?.queued,
        );
        // Never repeat a paid vector query as part of a background refresh.
        if (updated && !value("query").trim()) await search(offset);
      } catch (e) {
        error(e);
      }
    }, 2500);
  }
}
function libraryMenu(anchor, l) {
  actions(anchor, [
    ["名称与简介", "edit", () => libraryForm(l)],
    ["文档解析策略", "scan", () => openParsing(l)],
    ["模型与跨库依赖", "settings", () => settings(l)],
    ["删除知识库", "trash", () => deleteLibrary(l), "danger"],
  ]);
}
function libraryForm(l) {
  libraryTarget = l;
  $("libraryName").value = l?.title || "";
  $("libraryDescription").value = l?.description || "";
  $("librarySubmit").textContent = l ? "保存修改" : "创建知识库";
  $("deleteKB").hidden = !l;
  showPanel("libraryForm", l ? "管理知识库" : "新建知识库");
  $("libraryName").focus();
}
on("prefs", () => libraryMenu($("prefs"), byId(activeKB)));
on("newkb", () => libraryForm());
on(
  "libraryForm",
  async (e) => {
    e.preventDefault();
    const l = libraryTarget,
      title = value("libraryName").trim();
    if (!title) throw Error("请输入知识库名称");
    if (!l && !discard()) return;
    await exclusive(async () => {
      const r = await write(l ? "update_library" : "create_library", {
        kb: l?.id,
        expected: l?.management_version,
        title,
        description: value("libraryDescription"),
      });
      $("panel").close();
      await syncLibraries();
      if (!l) await browse(r.kb, true);
      else await search();
      notify(l ? "知识库信息已更新" : "已创建「" + title + "」");
    });
  },
  "submit",
);
function confirmDelete(title, warning, fn) {
  $("warning").textContent = warning;
  $("confirm").onclick = guard(() =>
    exclusive(async () => {
      await fn();
      $("panel").close();
      notify("已移入回收站，可随时恢复");
    }),
  );
  showPanel("confirmDelete", title);
  $("keep").focus();
}
function deleteLibrary(l) {
  if (!discard()) return;
  confirmDelete(
    "删除知识库",
    "将「" +
      l.title +
      "」及其中的资料移入回收站？\n当前可见 " +
      libSize(l) +
      " 份资料。" +
      (l.affected
        ? "另有 " + l.affected + " 个知识库引用此库，相关页面将暂时不可用。"
        : "") +
      "可在回收站恢复整个知识库。",
    async () => {
      await write("delete_library", {
        kb: l.id,
        expected: l.management_version,
      });
      await syncLibraries();
      await browse(activeKB || libraries[0]?.id || "", true);
    },
  );
}
on("deleteKB", () => deleteLibrary(libraryTarget));
function entry(parent, title, desc) {
  const line = el("div", "line"),
    info = el("div", "cut", title);
  info.title = title;
  info.append(el("small", "", desc));
  line.append(info);
  $(parent).append(line);
  return line;
}
function restoreIssue(row) {
  return {
    sources: "来源已变更或不可用，无法恢复",
    duplicate: "此标签已有新的 Wiki",
    membership: "标签下的原文已变化，请在标签目录重建",
  }[row.blocked];
}
async function trashItems() {
  $("binItems").replaceChildren();
  const kb = value("trashKB");
  if (!kb) return;
  const { results } = await api("list_trash", { kb });
  if (value("trashKB") !== kb) return;
  for (const r of results) {
    const line = entry(
      "binItems",
      r.title || "Wiki",
      restoreIssue(r) || (r.kind === "wiki" ? "Wiki" : "文档"),
    );
    line.prepend(fileIcon(r));
    if (r.available && byId(kb)?.edit)
      line.append(
        action("恢复", null, () => restore(r.id, r.version, r.version)),
      );
  }
}
async function trash() {
  chooseKB("trashKB", activeKB);
  $("binLibraries").replaceChildren();
  showPanel("bin", "回收站");
  const { results } = await api("removed_libraries");
  for (const l of results) {
    entry(
      "binLibraries",
      l.title,
      l.count + " 份资料 · " + dateLabel(l.removed),
    ).append(
      action("恢复", null, () =>
        exclusive(async () => {
          if (!discard()) return;
          await write("restore_library", {
            kb: l.id,
            expected: l.management_version,
          });
          $("panel").close();
          await syncLibraries();
          await browse(l.id, true);
          notify("知识库已恢复");
        }),
      ),
    );
  }
  await trashItems();
}
on("trash", trash);
on("trashKB", trashItems, "change");
on("inbox", () => openInbox(activeKB));
on(
  "auditKB",
  () => {
    reviewGroup = "work";
    return queue();
  },
  "change",
);
function changeView(next) {
  view = next;
  $("listing").classList.toggle("grid", next === "cards");
  for (const id of ["cards", "rows"])
    $(id).setAttribute("aria-pressed", String(id === view));
  localStorage.setItem("sh-view", view);
}
for (const id of ["cards", "rows"]) on(id, () => changeView(id));
changeView(view);
const orders = [
  ["", "默认排序"],
  ["latest", "最近更新"],
  ["oldest", "最早更新"],
  ["name", "名称排序"],
  ["size", "文件大小"],
];
on("order", () =>
  actions(
    $("order"),
    orders.map(([k, label]) => [
      label,
      k === sort ? "save" : null,
      () => {
        sort = k;
        return search(0);
      },
    ]),
  ),
);
function passageLabel(p) {
  return [
    p.page && "第 " + p.page + " 页",
    ...(p.section || []),
    "切片 " + (p.ordinal + 1),
  ]
    .filter(Boolean)
    .join(" › ");
}
function conflictLabel(c) {
  const winner =
    c.winner && (c.winner === c.first_version ? c.first_title : c.second_title);
  return (
    c.reason +
    " · " +
    (c.decision || "待裁定") +
    (winner ? " · 优先采用「" + winner + "」" : "")
  );
}
function listRow(r, ambiguous) {
  const line = el("div", "record");
  const file = el("div", "fileName");
  const open = action(r.title, null, () =>
    openItem(r.id, r.version, false, r.passage?.ordinal),
  );
  const label = [
    !activeKB ? byId(r.kb)?.title : null,
    ambiguous ? r.id.slice(0, 8) : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const sub = el("small", label ? "" : "compact", label);
  sub.append(
    el("span", "secondaryTime", (label ? " · " : "") + dateLabel(r.updated)),
  );
  open.append(sub);
  if (r.excerpt) {
    const line = el("small", "excerpt");
    const snippet = r.excerpt.replace(/\s+/g, " ").trim();
    const q = value("query").trim();
    const hit = snippet.toLowerCase().indexOf(q.toLowerCase());
    if (hit === -1) line.textContent = snippet;
    else
      line.append(
        snippet.slice(0, hit),
        el("mark", "", snippet.slice(hit, hit + q.length)),
        snippet.slice(hit + q.length),
      );
    if (r.passage) line.prepend(passageLabel(r.passage) + " · ");
    open.append(line);
  }
  file.append(fileIcon(r), open);
  const menu = action(
    "操作 " + r.title,
    "dots",
    () => itemMenu(menu, r),
    "icon-btn",
  );
  const library = byId(r.kb);
  if (r.format && !library?.download && !library?.edit && !library?.delete)
    menu.hidden = true;
  line.append(
    file,
    badgeList(r),
    el("span", "bytes", sizeLabel(r.bytes)),
    el("time", "", dateLabel(r.updated)),
    menu,
  );
  return line;
}
async function search(start = 0) {
  showScope();
  const query = value("query").trim();
  const current = ++seq;
  const args = {
    kb: activeKB || undefined,
    settings_revision: byId(activeKB)?.settings_revision,
    kind: kind || undefined,
    tag: tagFilter,
    query,
    sort: sort || undefined,
    offset: start,
  };
  $("order").querySelector("span").textContent = sort
    ? orders.find((o) => o[0] === sort)[1]
    : query
      ? "相关程度"
      : "最近更新";
  for (const b of $("filters").children)
    b.setAttribute("aria-pressed", String(b.dataset.filter === kind));
  $("listing").setAttribute("aria-busy", "true");
  let results, has_more, warning;
  try {
    ({ results, has_more, warning } = await api(
      query ? "search" : "catalog",
      args,
    ));
  } finally {
    if (current === seq) $("listing").removeAttribute("aria-busy");
  }
  if (current !== seq) return;
  $("searchWarning").hidden = !warning;
  $("searchWarning").textContent =
    warning === "settings_changed"
      ? "模型设置已变更，本次仅使用关键词。请刷新设置。"
      : warning
        ? "向量服务暂不可用，已使用关键词检索。"
        : "";
  if (!results.length && start) return search(Math.max(0, start - 100));
  offset = start;
  const names = results.map((r) => r.title);
  $("list").replaceChildren(
    ...results.map((r) =>
      listRow(r, names.indexOf(r.title) !== names.lastIndexOf(r.title)),
    ),
  );
  $("empty").hidden = !!results.length;
  $("listing").classList.toggle("blank", !results.length);
  $("pagination").hidden = !has_more && !start;
  $("range").textContent = offset + 1 + " – " + (offset + results.length);
  $("prev").disabled = !start;
  $("next").disabled = !has_more;
  if (!results.length) {
    const none = !libraries.length,
      filtered = !!query || tagFilter !== undefined,
      wiki = kind === "wiki";
    $("emptyTitle").textContent = none
      ? "创建第一个知识库"
      : filtered
        ? "未找到匹配的资料"
        : wiki
          ? "还没有 Wiki 页面"
          : kind
            ? "还没有文档"
            : "还没有资料";
    $("emptyHint").textContent = none
      ? "按项目或主题分别管理资料。"
      : filtered
        ? "试试其他关键词，或清除当前筛选。"
        : wiki
          ? "新建页面，整理已有文档中的知识。"
          : "拖入或选择文件，支持 PDF、Word、Excel、PPT、图片和文本。";
    $("emptyAction").hidden =
      !filtered &&
      (!writable ||
        (!none &&
          (wiki
            ? !(byId(activeKB)?.edit ?? libraries.some((l) => l.edit))
            : $("upload").disabled)));
    if ($("emptyAction").hidden)
      $("emptyHint").textContent = "当前权限下没有可浏览的资料。";
    $("emptyAction").replaceChildren(
      icon(filtered ? "close" : none || wiki ? "plus" : "up"),
      none
        ? "新建知识库"
        : filtered
          ? "清除筛选"
          : wiki
            ? "新建 Wiki"
            : "选择文件",
    );
    $("emptyAction").onclick = guard(() =>
      none
        ? libraryForm()
        : filtered
          ? browse(activeKB)
          : wiki
            ? newItem("wiki")
            : pick(),
    );
  }
}
on("prev", () => search(offset - 100));
on("next", () => search(offset + 100));
for (const b of $("filters").children)
  b.onclick = guard(() => {
    kind = b.dataset.filter;
    return search();
  });
on(
  "query",
  () => {
    seq++;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(
      guard(() => search()),
      260,
    );
  },
  "input",
);
on(
  "query",
  (e) => {
    if (e.key === "Enter") {
      clearTimeout(searchTimer);
      return search();
    }
  },
  "keydown",
);
function mode(detail, editMode = false) {
  editing = editMode;
  $("app").classList.toggle("reading", detail);
  $("browse").hidden = detail;
  $("detail").hidden = !detail;
  $("crumb").disabled = !detail;
  $("find").hidden = detail;
  $("focus").hidden = !detail;
  $("reader").hidden = editing;
  $("editor").hidden = !editing;
  $("cancel").hidden = $("save").hidden = $("bindings").hidden = !editing;
  for (const k of ["edit", "more", "history", "download"])
    $(k).hidden = editing;
  drawer(false);
  closePopup();
  $("scroll").scrollTop = 0;
}
async function browse(kb, force = false, preserve = false) {
  if (!force && !discard()) return;
  openSeq++;
  clearTimeout(searchTimer);
  if (!preserve) {
    tagFilter = undefined;
    kind = "";
    $("query").value = "";
    offset = 0;
  }
  activeKB = kb;
  item = {};
  resetEditor();
  saved = "";
  if (location.hash) history.replaceState(null, "", "/");
  mode(false);
  navigation();
  $("list").replaceChildren();
  await search(offset);
}
on("everything", () => browse(""));
for (const id of ["back", "crumb"]) on(id, () => browse(activeKB, false, true));
// Read the authorized version before browsing, which clears the fragment.
async function navigate(hash) {
  if (hash) {
    try {
      const { id, version, passage } = citation(hash);
      await openItem(id, version, false, passage, true);
    } catch (err) {
      if (err.message.includes("登录已失效")) throw err;
      await browse(libraries[0]?.id || "", true);
      history.replaceState(null, "", "/" + hash);
      error(err);
    }
  } else await browse(activeKB || libraries[0]?.id || "", true);
  $("login").hidden = true;
  $("app").hidden = false;
}
window.addEventListener(
  "hashchange",
  guard(async () => {
    if ($("app").hidden) return;
    if (!discard() || $("panel").open) {
      history.replaceState(null, "", locationFor(item));
      return;
    }
    await navigate(location.hash);
  }),
);
document.addEventListener("keydown", (e) => {
  if ($("app").hidden || $("panel").open) return;
  if (e.key === "Escape") closePopup();
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    if (!$("browse").hidden) $("query").focus();
  }
});

function itemMenu(anchor, r) {
  const l = byId(r.kb);
  actions(anchor, [
    l?.edit && ["编辑", "edit", () => openItem(r.id, r.version, true)],
    revisionAction(r),
    (l?.download || !r.format) && [
      "下载文件",
      "download",
      async () =>
        download(await api("fetch", { id: r.id, version: r.version })),
    ],
    l?.delete && ["删除资料", "trash", () => remove(r), "danger"],
  ]);
}
function remove(r) {
  confirmDelete(
    "删除资料",
    "将「" + r.title + "」移入回收站？引用此版本的 Wiki 将暂停显示。",
    async () => {
      await write("delete_item", { id: r.id, expected: r.version });
      await syncLibraries();
      await browse(activeKB, true, true);
    },
  );
}
async function download(r) {
  const link = el("a");
  link.href = URL.createObjectURL(
    r.file
      ? await (await fileResponse(r.version, "original")).blob()
      : new Blob([r.text], { type: "text/plain;charset=utf-8" }),
  );
  link.download = r.file
    ? r.file.name
    : /\.(md|markdown|txt|csv|json)$/i.test(r.title)
      ? r.title
      : r.title + (r.kind === "wiki" ? ".md" : ".txt");
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}
on("download", () => download(item));
on("more", () =>
  actions($("more"), [
    revisionAction(item),
    item.file?.view === "page" &&
      byId(item.kb)?.edit && ["按当前策略重新解析", "scan", reparseItem],
    item.kind === "document" &&
      byId(item.kb)?.manage && [
        "来源权威等级 · " + item.authority,
        "settings",
        setPriority,
      ],
    item.kind === "document" &&
      byId(item.kb)?.edit && ["报告冲突", "inbox", reportConflict],
    byId(item.kb)?.delete && [
      "删除资料",
      "trash",
      () => remove(item),
      "danger",
    ],
  ]),
);
async function restore(id, expected, version) {
  if (!discard() || !confirm("确认将所选版本恢复为最新版本？")) return;
  await exclusive(async () => {
    await write("restore_version", { id, expected, version });
    $("panel").close();
    await syncLibraries();
    await openItem(id);
    notify("已恢复为新版本");
  });
}
on("history", async () => {
  showPanel("versions", "历史版本");
  $("versions").replaceChildren();
  const current = item;
  const rows = await api("list_versions", { id: current.id });
  if (current !== item || $("versions").hidden) return;
  for (const r of rows.results) {
    const line = entry(
      "versions",
      dateLabel(r.created),
      (r.available ? r.title + " · " + sizeLabel(r.bytes) : restoreIssue(r)) +
        " · " +
        r.origin +
        " · " +
        r.version.slice(0, 8),
    );
    if (r.available)
      $("versions").append(
        historyDetails("查看此版本正文", current.id, r.version),
      );
    if (r.version === item.version) line.append(el("small", "", "当前版本"));
    else if (r.available && byId(item.kb)?.edit)
      line.append(
        action("恢复", "history", () =>
          restore(item.id, item.version, r.version),
        ),
      );
  }
});
function newItem(type) {
  const choices = libraries.filter((l) =>
    type === "document" ? l.upload : l.edit,
  );
  const kb = activeKB || choices[0]?.id;
  if (!kb) return libraryForm();
  if (!activeKB && choices.length > 1) {
    const choice = $("destinationChoice");
    chooseKB("destinationChoice", kb, choices);
    showPanel("chooseLibrary", "选择目标知识库");
    $("useLibrary").onclick = guard(() => {
      closePanel();
      display({ kind: type, kb: choice.value }, true);
    });
  } else display({ kind: type, kb }, true);
}
on("new", () =>
  actions($("new"), [
    (byId(activeKB)?.upload ?? libraries.some((l) => l.upload)) && [
      "新建文档",
      "doc",
      () => newItem("document"),
    ],
    (byId(activeKB)?.edit ?? libraries.some((l) => l.edit)) && [
      "新建 Wiki",
      "wiki",
      () => newItem("wiki"),
    ],
    ["新建知识库", "book", () => libraryForm()],
  ]),
);
function sheetColumn(n) {
  let name = "";
  for (n++; n > 0; n = Math.floor((n - 1) / 26))
    name = String.fromCharCode(65 + ((n - 1) % 26)) + name;
  return name;
}
function sheetView(rows) {
  if (!rows.length) return el("p", "blankSheet", "此工作表没有数据");
  const table = el("table", "sheetTable");
  const head = el("tr");
  head.append(el("th"));
  const width = Math.max(...rows.map(([, cells]) => cells.length));
  for (let i = 0; i < width; i++) head.append(el("th", "", sheetColumn(i)));
  const thead = el("thead");
  thead.append(head);
  table.append(thead);
  const body = el("tbody");
  for (const [index, cells] of rows) {
    const tr = el("tr");
    tr.append(el("th", "", index));
    for (const v of cells) tr.append(el("td", "", v));
    if (cells.length < width) {
      const padding = el("td");
      padding.colSpan = width - cells.length;
      tr.append(padding);
    }
    body.append(tr);
  }
  table.append(body);
  return table;
}

function filePreview(root, r) {
  const { view, pages, ocr, blank } = r.file;
  const sheet = view === "sheet";
  const query = value("query").trim().toLowerCase();
  const sections = r.text.split("\f");
  const bar = el("nav", "fileBar"),
    tabs = el("div", "fileTabs"),
    nav = el("div", "pageNav"),
    stage = el("div", "pageStage");
  let index = r.passage?.page
    ? r.passage.page - 1
    : Math.max(
        0,
        sections.findIndex((s) => s.toLowerCase().includes(query)),
      );
  if (index >= pages.length) index = 0;
  let generation = 0,
    zoom = 100;
  const select = el("select");
  select.setAttribute("aria-label", sheet ? "工作表与行号" : "选择页面");
  pages.forEach((label, i) => select.add(new Option(label, i)));
  select.onchange = () => go(Number(select.value));
  const prev = action("上一页", "back", () => go(index - 1), "icon-btn");
  const next = action("下一页", "forward", () => go(index + 1), "icon-btn");
  nav.append(prev, select, el("small", "", "/ " + pages.length), next);
  const visual = action(sheet ? "工作表" : "版式预览", null, () => go(index));
  const text = action("解析文本", null, () => {
    generation++;
    state(true);
    const content = el("div", "plain", r.text);
    const at = query ? r.text.toLowerCase().indexOf(query) : -1;
    if (at >= 0) {
      const hit = el("mark", "", r.text.slice(at, at + query.length));
      content.replaceChildren(
        r.text.slice(0, at),
        hit,
        r.text.slice(at + query.length),
      );
      stage.replaceChildren(content);
      hit.scrollIntoView({ block: "nearest" });
    } else stage.replaceChildren(content);
  });
  const size = action("100%", null, () => scale(100));
  const controls = el("div", "pageZoom");
  controls.append(
    action("−", null, () => scale(zoom - 25)),
    size,
    action("+", null, () => scale(zoom + 25)),
  );
  function scale(percent) {
    zoom = Math.max(50, Math.min(250, percent));
    size.textContent = zoom + "%";
    stage.style.setProperty("--zoom", zoom + "%");
  }
  tabs.append(visual, text);
  bar.append(tabs, el("span", "spacer"), nav, controls);
  root.append(bar, stage);
  if (ocr.length || blank.length || r.file.fallback?.length) {
    const notes = [];
    if (ocr.length)
      notes.push(
        r.file.engines
          ? Object.entries(r.file.engines)
              .map(([name, n]) => name + " · " + n + " 页")
              .join(" / ")
          : ocr.length + " 页已识别",
      );
    if (r.file.fallback?.length)
      notes.push(
        r.file.fallback.length +
          " 页识别服务不可用或无结果，已尝试保留本地内容",
      );
    if (blank.length)
      notes.push(blank.length + " 页未提取到文字，可在「编辑」中补录");
    stage.before(el("small", "fileNote", notes.join(" · ")));
  }
  function state(plain) {
    for (const [btn, selected] of [
      [visual, !plain],
      [text, plain],
    ])
      btn.setAttribute("aria-pressed", String(selected));
    nav.hidden = plain;
    controls.hidden = plain || sheet;
    stage.classList.toggle("textMode", plain);
    stage.classList.toggle("isSheet", sheet && !plain);
    stage.scrollTo(0, 0);
  }
  async function go(i) {
    state(false);
    index = i;
    const current = ++generation;
    prev.disabled = i === 0;
    next.disabled = i === pages.length - 1;
    select.value = String(i);
    stage.replaceChildren(el("small", "loadingPage", "正在载入…"));
    try {
      const response = await fileResponse(r.version, "pages/" + i);
      const data = sheet ? await response.json() : await response.blob();
      if (current !== generation || !stage.isConnected) return;
      if (sheet) stage.replaceChildren(sheetView(data));
      else {
        const img = el("img");
        img.alt = r.title + " · " + pages[i];
        img.src = URL.createObjectURL(data);
        img.onload = img.onerror = () => URL.revokeObjectURL(img.src);
        stage.replaceChildren(img);
      }
    } catch {
      if (current === generation)
        stage.replaceChildren(
          el("small", "loadingPage", "此版本预览不可用，请重新打开资料。"),
        );
    }
  }
  go(index);
}

function preview(r) {
  const root = $("contents");
  root.replaceChildren();
  const citation = $("citation");
  citation.hidden = !r.passage;
  citation.replaceChildren();
  if (r.passage) {
    const summary = el("summary", "", passageLabel(r.passage));
    const detail = el("details");
    detail.open = true;
    const excerpt = el("pre", "", r.passage.text);
    detail.append(summary, excerpt);
    citation.append(detail);
  }
  if (r.file) return filePreview(root, r);
  // Only semantic nodes emitted by the parser; uploaded HTML stays text.
  if (r.markdown) {
    let parent = root;
    for (const node of r.markdown) {
      if (node === null) {
        if (parent !== root) parent = parent.parentElement;
        continue;
      }
      if (typeof node === "string") {
        parent.append(node);
        continue;
      }
      const [tag, text] = node;
      const child = el(tag);
      parent.append(child);
      if (tag === "a") {
        child.href = text;
        child.target = "_blank";
        child.rel = "noopener noreferrer";
      }
      if (tag === "code") child.textContent = text;
      else if (!["hr", "br"].includes(tag)) parent = child;
    }
  } else if (r.table) {
    const table = el("table");
    for (const [i, row] of r.table.entries()) {
      const tr = el("tr");
      for (const v of row) tr.append(el(i ? "td" : "th", "", v));
      table.append(tr);
    }
    root.append(
      el(
        "small",
        "",
        "表格预览最多显示前 201 行、40 列，编辑和下载保留完整内容。",
      ),
      table,
    );
  } else if (r.title.toLowerCase().endsWith(".json")) {
    // Keep long integers, decimals, exponents and duplicate keys verbatim.
    root.append(el("pre", "", r.text));
  } else root.append(el("div", "plain", r.text));
}
let refNames = new Map();
function showLinks() {
  const related = $("related");
  related.replaceChildren();
  const selected = new Set();
  for (const [key, values] of [
    ["sources", split("sources")],
    ["links", split("links")],
    ["backlinks", item.backlinks || []],
  ]) {
    for (const id of values) {
      if (selected.has(id)) continue;
      selected.add(id);
      const info = refNames.get(id);
      if (!editing && key === "sources" && info?.id) selected.add(info.id);
      const name = info?.title || id.slice(0, 8);
      const title =
        { sources: "来源", links: "关联", backlinks: "反向链接" }[key] +
        " · " +
        name;
      if (
        editing &&
        key !== "backlinks" &&
        !(key === "sources" && item.wiki_tag)
      )
        related.append(
          action(title, "close", () => {
            $(key).value = split(key)
              .filter((x) => x !== id)
              .join(",");
            showLinks();
            stats();
          }),
        );
      else
        related.append(
          action(title, "right", () => {
            if (discard())
              return openItem(
                info?.id || id,
                key === "sources" ? id : undefined,
              );
          }),
        );
    }
  }
  $("relations").hidden = !editing && !related.childElementCount;
}
async function options(id) {
  const source = id === "addsource";
  const lib = byId(item.kb);
  const choices = [],
    epoch = openSeq;
  for (let start = 0; ; start += 100) {
    const { results, has_more } = await api("catalog", {
      kb: source ? undefined : item.kb,
      kind: source ? "document" : undefined,
      offset: start,
    });
    if (epoch !== openSeq) return;
    for (const r of results) {
      if (
        r.id === item.id ||
        !(r.kb === lib.id || lib.dependencies.includes(r.kb))
      )
        continue;
      refNames.set(r.id, r);
      refNames.set(r.version, r);
      choices.push(
        new Option(
          (r.kb === lib.id ? "" : byId(r.kb)?.title + " / ") +
            r.title +
            " · " +
            r.version.slice(0, 8),
          source ? r.version : r.id,
        ),
      );
    }
    if (!has_more) break;
  }
  $(id).replaceChildren(
    new Option(source ? "选择引用原文…" : "选择关联资料…", ""),
    ...choices,
  );
  showLinks();
}
for (const [id, key] of [
  ["addsource", "sources"],
  ["addlink", "links"],
]) {
  on(
    id,
    () => {
      if (value(id))
        $(key).value = [...new Set([...split(key), value(id)])].join(",");
      $(id).selectedIndex = 0;
      stats();
      showLinks();
    },
    "change",
  );
  on(key, showLinks, "change");
}
function display(r, editingNow) {
  item = r;
  resetEditor();
  editRevision = byId(r.kb)?.settings_revision;
  history.replaceState(null, "", locationFor(r));
  mode(true, editingNow);
  $("reader")
    .closest("article")
    .classList.toggle("fileArticle", !!r.file && !editingNow);
  $("sourceNotice").hidden = !r.file;
  const lib = byId(r.kb);
  $("edit").hidden = editingNow || !lib?.edit || r.topic_outdated === true;
  $("history").hidden = editingNow || !lib?.history;
  $("more").hidden =
    editingNow ||
    (!lib?.delete && !(r.kind === "document" && (lib?.edit || lib?.manage)));
  $("download").hidden = editingNow || r.file?.download === false;
  $("download").title = r.file ? "下载原件" : "下载文件";
  $("crumb").textContent = byId(r.kb)?.title || "知识库";
  $("current").textContent =
    r.title || (r.kind === "wiki" ? "新建 Wiki" : "新建文档");
  $("title").placeholder =
    r.kind === "wiki" ? "输入 Wiki 标题" : "输入文档标题";
  $("sourceFields").hidden = $("sourceId").hidden =
    r.kind !== "wiki" || !!r.wiki_tag;
  $("tagSourceNotice").hidden = !r.wiki_tag;
  $("tagSourceNotice").textContent = r.wiki_tag
    ? "此页汇总「" + r.wiki_tag + "」下的原文。可在原文中修改标签来调整来源。"
    : "";
  $("synthesize").hidden =
    r.kind !== "wiki" || !!r.id || !byId(r.kb)?.generator;
  $("tagMode").hidden = r.kind !== "document";
  $("tagMode").value =
    r.kind === "document" && (!r.id || r.automatic_tags) ? "auto" : "manual";
  $("tags").placeholder =
    r.kind === "document" ? "输入标签可切换为手动维护" : "标签用逗号分隔";
  $("repairNotice").hidden = !r.repair;
  $("metadata").hidden = !r.id;
  $("metadata").open = false;
  $("revision").textContent = r.id
    ? "资料 ID " + r.id + " · 版本 " + r.version
    : "";
  for (const k of ["title", "tags", "links", "sources"])
    $(k).value = r[k] || "";
  $("body").value = r.text || "";
  $("disputes").textContent = (r.conflicts || []).map(conflictLabel).join("\n");
  refNames = new Map();
  for (const e of r.evidence || []) {
    refNames.set(e.version, e);
    refNames.set(e.id, e);
  }
  for (const e of r.related || []) refNames.set(e.id, e);
  showLinks();
  $("relations").open = !!(
    r.sources?.length ||
    r.links?.length ||
    r.backlinks?.length
  );
  saved = snapshot();
  stats();
  if (editingNow) {
    $("title").focus();
    $("addlink").replaceChildren(new Option("正在读取…", ""));
    options("addlink").catch(error);
    if (r.kind === "wiki" && !r.wiki_tag) {
      $("addsource").replaceChildren(new Option("正在读取…", ""));
      options("addsource").catch(error);
    }
  } else {
    $("readTitle").textContent = r.title;
    $("meta").replaceChildren(
      el(
        "small",
        "",
        r.file
          ? r.file.format.toUpperCase() + " · " + sizeLabel(r.file.bytes)
          : r.kind === "wiki"
            ? "Wiki 页面"
            : "文档",
      ),
      el("small", "", "更新于 " + dateLabel(r.created)),
      badgeList(r),
    );
    if (r.topic_outdated) {
      $("meta").append(
        action(
          "有新原文尚未收录，查看标签进度",
          null,
          () => openTopics(r.wiki_tag, r.kb),
          "badge warn",
        ),
      );
    }
    preview(r);
  }
}
async function openItem(
  id,
  version,
  editMode = false,
  passage,
  landing = false,
) {
  const epoch = ++openSeq;
  const r = await api("fetch", { id, version, passage });
  if (epoch !== openSeq) return;
  if (landing) {
    activeKB = r.kb;
    tagFilter = undefined;
    kind = "";
    offset = 0;
    $("query").value = "";
    navigation();
  }
  if (editMode && r.topic_outdated) {
    notify("此标签有新的原文。请先核对或重建页面，再编辑正文。");
    editMode = false;
  }
  display(r, editMode);
}
on("edit", () => display(item, true));
on("cancel", () => {
  if (!discard()) return;
  if (item.id && !item.repair) display(item, false);
  else return browse(activeKB, true, true);
});
async function setPriority() {
  if (changed()) throw Error("请先保存正文修改");
  const raw = prompt(
    "输入 0–32767 的整数。数值越高，裁定时优先级越高。",
    item.authority,
  );
  if (raw === null) return;
  if (!/^\d+$/.test(raw.trim()) || Number(raw) > 32767)
    throw Error("请输入 0–32767 的整数");
  await write("authority", {
    kb: item.kb,
    id: item.id,
    expected: item.version,
    weight: Number(raw),
  });
  if (!changed()) await openItem(item.id);
}
async function reportConflict() {
  if (changed()) throw Error("请先保存正文修改");
  const original = item;
  $("conflictDoc").replaceChildren(new Option("选择同库中的另一份原文", ""));
  $("conflictReason").value = "";
  $("submitConflict").disabled = true;
  showPanel("reportPanel", "报告冲突 · " + original.title);
  for (let offset = 0; ; offset += 100) {
    const { results, has_more } = await api("catalog", {
      kb: original.kb,
      kind: "document",
      offset,
      sort: "name",
    });
    if (item !== original || !$("panel").open || $("reportPanel").hidden)
      return;
    for (const d of results)
      if (d.id !== original.id)
        $("conflictDoc").add(
          new Option(d.title + " · " + d.version.slice(0, 8), d.version),
        );
    if (!has_more) break;
  }
  $("submitConflict").disabled = $("conflictDoc").options.length === 1;
  if ($("submitConflict").disabled) notify("当前库还没有可供对比的其他原文。");
}
on("submitConflict", () =>
  exclusive(async () => {
    const version = value("conflictDoc"),
      reason = value("conflictReason").trim();
    if (!version || !reason) throw Error("请选择对比原文并填写冲突说明");
    const result = await write("report_conflict", {
      kb: item.kb,
      expected: item.version,
      version,
      reason,
    });
    $("panel").close();
    await syncLibraries();
    await openItem(item.id);
    notify(
      result.winner ? "已根据来源权威等级裁定" : "已记录，请在审核与冲突中裁定",
    );
  }),
);

let reviewGroup = "work",
  reviewRequest = 0,
  reviewData = {};
const reviewLabels = {
  work: "待处理",
  queued: "排队中",
  repair: "待核对",
  conflict: "冲突",
};
const edits = new Map();
function discardReview() {
  if (
    edits.size &&
    !confirm("尚有未发布的草稿修改。关闭后将放弃这些修改，继续吗？")
  )
    return false;
  edits.clear();
  return true;
}
async function openInbox(kb, group = "work") {
  chooseKB(
    "auditKB",
    kb || libraries.find((l) => l.attention || l.repairs)?.id,
  );
  reviewGroup = group;
  showPanel("reviews", "审核与冲突");
  await queue();
}
function textDetails(label, load) {
  const detail = el("details", "textDetails");
  detail.append(el("summary", "", label));
  detail.ontoggle = guard(async () => {
    if (!detail.open || detail.childElementCount > 1) return;
    const text = el("pre", "", "正在读取正文…");
    detail.append(text);
    try {
      text.textContent = await load();
    } catch (e) {
      text.remove();
      detail.open = false;
      throw e;
    }
  });
  return detail;
}
function sourceDetails(source) {
  const changed = source.previous && source.previous !== source.version;
  return textDetails(
    (changed ? "已换版 · " : "") +
      source.title +
      " · " +
      source.version.slice(0, 8),
    async () =>
      (await api("fetch", { id: source.id, version: source.version })).text,
  );
}
function historyDetails(label, id, version, task) {
  return textDetails(label, async () => {
    const doc = await api("version_text", { id, version, task });
    return doc.title + "\n\n" + doc.text;
  });
}
function renderReview() {
  const kb = value("auditKB");
  for (const tab of $("reviewTabs").children) {
    const group = tab.dataset.group;
    tab.setAttribute("aria-pressed", String(group === reviewGroup));
    tab.textContent =
      reviewLabels[group] + " " + (reviewData[group]?.length || 0);
  }
  $("queue").replaceChildren();
  for (const row of reviewData[reviewGroup] || []) {
    const card = el("section", "reviewCard"),
      buttons = el("div", "reviewButtons");
    $("queue").append(card);
    const add = (title, fn, primary = false) =>
      buttons.append(
        action(title, null, () => exclusive(fn), primary ? "primary" : ""),
      );
    const process = async (extra) => {
      const result = await write("review", { kb, id: row.id, ...extra });
      edits.delete(row.id);
      await syncLibraries();
      await queue();
      if (result.id && !$("browse").hidden && !value("query").trim())
        await search(offset);
      notify(
        result.queued
          ? "已重新排队"
          : result.rejected
            ? row.state === "failed"
              ? "已移除失败任务"
              : "已拒绝草稿"
            : "已发布「" + row.topic + "」",
      );
    };
    if (reviewGroup === "repair") {
      card.append(
        el("strong", "", row.title),
        el(
          "small",
          "",
          "原文已换版，页面已暂停显示。展开核对新版原文后再编辑。",
        ),
      );
      for (const s of row.evidence) {
        card.append(sourceDetails(s));
        if (s.previous && s.previous !== s.version)
          card.append(
            historyDetails(
              "对照旧版 · " + s.previous.slice(0, 8),
              s.id,
              s.previous,
            ),
          );
      }
      add(
        "核对并编辑",
        async () => {
          if (!discard() || !discardReview()) return;
          const { results } = await api("repairs", { kb, id: row.id });
          const current = results[0];
          if (
            !current ||
            current.version !== row.version ||
            JSON.stringify(current.sources) !== JSON.stringify(row.sources)
          )
            throw Error("来源或页面已变更，请刷新后重新核对");
          $("panel").close();
          openSeq++;
          display({ ...current, repair: true }, true);
        },
        true,
      );
    } else if (reviewGroup === "conflict") {
      card.append(
        el("strong", "", row.decision ? "已裁定" : "待裁定"),
        el("pre", "", row.reason),
        sourceDetails(row.first),
        sourceDetails(row.second),
      );
      if (row.decision) {
        const winner = [row.first, row.second].find(
          (d) => d.version === row.winner,
        );
        card.append(
          el(
            "p",
            "",
            row.decision +
              (winner ? " · 优先采用「" + winner.title + "」" : ""),
          ),
        );
      } else {
        const suggestion = el("pre");
        suggestion.hidden = true;
        card.append(suggestion);
        if (byId(kb)?.generator && byId(kb)?.manage)
          add("AI 分析", async () => {
            suggestion.textContent = (
              await api("advice", {
                id: row.id,
                settings_revision: byId(kb)?.settings_revision,
              })
            ).advice;
            suggestion.hidden = false;
          });
        if (byId(kb)?.manage)
          add(
            "裁定",
            async () => {
              const decision = prompt("裁定依据")?.trim();
              if (!decision) return;
              await write("resolve_conflict", { kb, id: row.id, decision });
              await syncLibraries();
              await queue();
              if (item.id && !editing && !$("detail").hidden)
                await openItem(item.id);
              else if (!$("browse").hidden && !value("query").trim())
                await search(offset);
            },
            true,
          );
      }
    } else {
      card.append(
        el("strong", "", row.topic),
        el(
          "small",
          "",
          [
            stateLabel[row.state],
            row.target ? "更新已有页面" : "新建页面",
            row.model || "本地原文摘录",
            dateLabel(row.created),
          ].join(" · "),
        ),
      );
      const sources = el("details");
      sources.append(
        el("summary", "", "核对原文 · " + row.evidence.length + " 份"),
      );
      for (const source of row.evidence) sources.append(sourceDetails(source));
      card.append(sources);
      for (const c of row.conflicts || [])
        card.append(el("p", "", conflictLabel(c)));
      if (row.human_edited)
        card.append(
          el(
            "p",
            "",
            "此页曾经手动编辑。批准后会替换当前正文，原版本保留在历史中。",
          ),
        );
      if (row.state === "failed" && byId(kb)?.manage) {
        card.append(
          el(
            "p",
            "",
            row.model
              ? "请检查模型连接和输入长度。可重新排队，或移除本次任务并保留已有版本。"
              : "发布失败。可重新排队，或移除本次任务并保留已有版本。",
          ),
        );
        if (row.can_edit) add("重新排队", () => process({ retry: true }));
        add("移除失败任务", () => {
          if (
            confirm(
              "移除「" + row.topic + "」的失败任务？已有页面和原文会保留。",
            )
          )
            return process({ reject: true });
        });
      }
      if (row.state === "review") {
        if (row.target && byId(kb)?.history && byId(kb)?.manage && row.can_edit)
          card.append(
            historyDetails(
              "对照原有 Wiki 正文 · " + row.baseline.slice(0, 8),
              row.target,
              row.baseline,
              row.id,
            ),
          );
        const preview = el("pre", "", row.draft);
        card.append(preview);
        if (byId(kb)?.manage && row.can_edit) {
          const editor = el("textarea");
          editor.setAttribute("aria-label", "审核正文 · " + row.topic);
          editor.value = edits.get(row.id) ?? row.draft;
          editor.hidden = !edits.has(row.id);
          preview.hidden = !editor.hidden;
          editor.oninput = () =>
            editor.value === row.draft
              ? edits.delete(row.id)
              : edits.set(row.id, editor.value);
          card.append(editor);
          add("编辑草稿", () => {
            editor.hidden = false;
            preview.hidden = true;
            editor.focus();
          });
          add(
            "批准发布",
            () => process(edits.has(row.id) ? { body: editor.value } : {}),
            true,
          );
          add("拒绝", () => {
            if (confirm("拒绝「" + row.topic + "」的这份草稿？"))
              return process({ reject: true });
          });
        }
      }
    }
    if (buttons.childElementCount) card.append(buttons);
  }
}
for (const tab of $("reviewTabs").children)
  tab.onclick = () => {
    reviewGroup = tab.dataset.group;
    renderReview();
  };
async function queue() {
  const kb = value("auditKB"),
    request = ++reviewRequest;
  reviewData = {};
  renderReview();
  if (!kb) return;
  $("queue").textContent = "正在读取…";
  const [tasks, repairs, conflicts] = await Promise.all([
    api("tasks", { kb, include_queued: true }),
    api("repairs", { kb }),
    api("list_conflicts", { kb }),
  ]);
  if (request !== reviewRequest || value("auditKB") !== kb) return;
  reviewData = {
    work: tasks.results.filter((r) => r.state !== "queued"),
    queued: tasks.results.filter((r) => r.state === "queued"),
    repair: repairs.results,
    conflict: conflicts.results,
  };
  if (
    reviewGroup === "queued" &&
    !reviewData.queued.length &&
    reviewData.work.length
  )
    reviewGroup = "work";
  if (reviewGroup === "work" && !reviewData.work.length) {
    if (reviewData.repair.length) reviewGroup = "repair";
    else if (reviewData.conflict.some((x) => !x.decision))
      reviewGroup = "conflict";
    else if (reviewData.queued.length) reviewGroup = "queued";
  }
  renderReview();
}
on("refresh", async () => {
  await syncLibraries();
  await queue();
});
on("logout", () => {
  if (!discard()) return;
  saved = "";
  sessionStorage.removeItem("auth");
  location.replace("/");
});

// Share actions and live state getters, keeping in-progress forms module-local.
const ui = {
  $,
  value,
  split,
  on,
  guard,
  entry,
  action,
  notify,
  byId,
  openItem,
  syncLibraries,
  showPanel,
  closePanel,
  fileIcon,
  chooseKB,
  libraryForm,
  sizeLabel,
  exclusive,
  browse,
  stats,
  el,
  discard,
  get item() {
    return item;
  },
  get editing() {
    return editing;
  },
  get editRevision() {
    return editRevision;
  },
  get activeKB() {
    return activeKB;
  },
  get libraries() {
    return libraries;
  },
  get models() {
    return models;
  },
  get submitting() {
    return submitting;
  },
  get writable() {
    return writable;
  },
};
const { settings, openParsing, describePlan } = settingsActions(ui);
const { revisionAction, reparseItem, pick } = uploadActions(ui, describePlan);
const resetEditor = editorActions(ui);
await startLogin({ changed, syncLibraries, stats, navigate, on, guard, value });
