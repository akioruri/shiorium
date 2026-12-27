import { write, retryable, config } from "./session.js";
export function editorActions(ui) {
  const {
    $,
    on,
    value,
    split,
    syncLibraries,
    openItem,
    notify,
    stats,
    byId,
    browse,
  } = ui;
  const save = retryable(),
    synthesis = retryable();
  on("save", async () => {
    if (!ui.editing || $("app").inert) return;
    const item = ui.item;
    if (!value("title").trim() || !value("body").trim())
      throw Error("请填写标题和正文");
    $("app").inert = true;
    $("state").textContent = "正在保存…";
    try {
      const op =
        (item.id ? "update_" : "create_") +
        (item.kind === "wiki" ? "page" : "document");
      const payload = {
        id: item.id,
        expected: item.version,
        kb: item.kb,
        title: value("title").trim(),
        body: value("body"),
        tags: split("tags"),
        tag_mode: item.kind === "document" ? value("tagMode") : undefined,
        sources: split("sources"),
        links: split("links"),
        settings_revision: ui.editRevision,
      };
      const data = { ...payload, request_id: save.id([op, payload]) };
      if (new Blob([JSON.stringify(data)]).size > config.limits.editor)
        throw Error(
          "保存请求不能超过 " +
            ui.sizeLabel(config.limits.editor) +
            "，请拆分正文或调整服务设置。",
        );
      const r = await write(op, data);
      // A failed follow-up read can safely repeat the same successful write.
      await syncLibraries();
      await openItem(r.id, r.version);
      notify(r.duplicate ? "已保存，库内有相同内容的资料" : "已保存新版本");
    } finally {
      $("app").inert = false;
      stats();
    }
  });
  on("copy", async () => {
    await navigator.clipboard.writeText("bash scripts/personal-local.sh token");
    notify("已复制命令");
  });
  on("synthesize", async () => {
    if ($("app").inert) return;
    const kb = ui.item.kb,
      title = value("title").trim(),
      sources = split("sources");
    if (!title || !sources.length || sources.length > 30)
      throw Error("请先填写标题并选择 1 至 30 份原文");
    const unsaved =
      value("body").trim() || split("tags").length || split("links").length;
    if (
      !confirm(
        "将向「" +
          byId(kb).generator +
          "」发送标题和 " +
          sources.length +
          " 份所选原文，可能产生费用。" +
          (unsaved
            ? "生成后将离开编辑器，未保存的正文、标签和关联会丢失。"
            : "") +
          "继续吗？",
      )
    )
      return;
    $("app").inert = true;
    try {
      const payload = {
        kb,
        title,
        sources,
        settings_revision: ui.editRevision,
      };
      await write("synthesize", {
        ...payload,
        request_id: synthesis.id(payload),
      });
      await syncLibraries();
      await browse(kb, true);
      notify("已安排整理。可在审核与冲突中查看进度。");
    } finally {
      $("app").inert = false;
    }
  });
  return () => {
    save.reset();
    synthesis.reset();
  };
}
