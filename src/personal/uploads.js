import {
  random,
  authorization,
  checkResponse,
  retryable,
  config,
} from "./session.js";
export function uploadActions(ui, describePlan) {
  const {
    $,
    value,
    entry,
    action,
    notify,
    byId,
    openItem,
    syncLibraries,
    showPanel,
    fileIcon,
    chooseKB,
    libraryForm,
    sizeLabel,
    split,
    guard,
    on,
    exclusive,
    browse,
  } = ui;
  // A staged batch never overwrites an existing same-name item.
  let pending = [];
  function updateBatch() {
    $("pending").replaceChildren();
    for (const p of pending) {
      const line = entry(
        "pending",
        p.file.name,
        sizeLabel(p.file.size) + " · " + p.status,
      );
      line.classList.toggle("failed", p.failed);
      line.prepend(fileIcon({ title: p.file.name }));
      if (!ui.submitting)
        line.append(
          action(
            "移除",
            "close",
            () => {
              pending = pending.filter((x) => x !== p);
              updateBatch();
            },
            "icon-btn",
          ),
        );
    }
    $("progress").textContent = pending.length
      ? "已上传 " +
        pending.filter((p) => p.done).length +
        " / " +
        pending.length
      : "";
    $("commitUpload").disabled = !pending.some((p) => !p.done && !p.invalid);
    $("commitUpload").textContent = pending.some((p) => p.failed && !p.invalid)
      ? "重试失败项"
      : "开始上传";
  }
  const allowedFormats = $("file").accept.split(",");
  function fileIssue(file) {
    if (!allowedFormats.some((ext) => file.name.toLowerCase().endsWith(ext)))
      return "暂不支持此格式";
    const limits = config.limits;
    const max = /\.(txt|md|markdown|json|csv)$/i.test(file.name)
      ? Math.min(limits.upload, limits.text)
      : limits.upload;
    if (file.size > max) return "超过单文件上限 " + sizeLabel(max);
    return file.size ? "" : "空文件";
  }
  // Send the original bytes. Keep the request ID stable on retries.
  function uploadSource(file, params, progress, tags = []) {
    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open(
        "POST",
        "/files?" +
          new URLSearchParams({
            ...params,
            name: file.name,
          }),
      );
      xhr.setRequestHeader("Authorization", authorization());
      xhr.setRequestHeader("Content-Type", "application/octet-stream");
      if (tags.length) {
        const bytes = new TextEncoder().encode(JSON.stringify(tags));
        xhr.setRequestHeader(
          "X-Shiorium-Tags",
          btoa(String.fromCharCode(...bytes)),
        );
      }
      xhr.upload.onprogress = (e) => {
        if (e.lengthComputable && e.loaded < e.total)
          progress("上传中 · " + Math.round((e.loaded / e.total) * 100) + "%");
      };
      xhr.upload.onload = () => progress("正在解析并建立索引…");
      xhr.onerror = xhr.onabort = () =>
        reject(Error("上传中断，请检查连接后重试"));
      xhr.onload = async () => {
        try {
          const res = await checkResponse(
            new Response(xhr.responseText, { status: xhr.status }),
          );
          resolve(await res.json());
        } catch (e) {
          reject(e);
        }
      };
      xhr.send(file);
    });
  }
  function enqueue(files) {
    for (const file of files) {
      const invalid = fileIssue(file);
      pending.push({
        file,
        request_id: random(),
        invalid,
        failed: !!invalid,
        status: invalid || "待上传",
      });
    }
    updateBatch();
  }
  function upload(files = []) {
    if (!ui.libraries.length) return libraryForm();
    pending = [];
    chooseKB(
      "destination",
      ui.activeKB,
      ui.libraries.filter((l) => l.upload),
    );
    uploadPlan();
    $("batchTags").value = "";
    $("batchTags").disabled = $("destination").disabled = false;
    showPanel("uploads", "上传文件");
    enqueue(files);
  }
  function pick() {
    $("file").click();
  }
  on("upload", () => upload());
  on("pick", pick);
  on(
    "file",
    () => {
      const files = [...$("file").files];
      $("file").value = "";
      if (!files.length) return;
      if (!$("panel").open) upload(files);
      else enqueue(files);
    },
    "change",
  );
  function dragFiles(e) {
    return e.dataTransfer?.types.includes("Files");
  }
  function dragEnd() {
    $("drop").hidden = true;
    $("pick").classList.remove("dragging");
    $("pickRevision").classList.remove("dragging");
  }
  function dropTarget() {
    if ($("app").hidden || ui.submitting || !ui.writable) return;
    if (!$("panel").open)
      return $("browse").hidden || $("upload").disabled ? null : "drop";
    if (!$("uploads").hidden) return "pick";
    if (!$("replaceVersion").hidden) return "pickRevision";
  }
  document.addEventListener("dragover", (e) => {
    if (!dragFiles(e)) return;
    e.preventDefault();
    const target = dropTarget();
    if (target === "drop") $("drop").hidden = false;
    else if (target) $(target).classList.add("dragging");
  });
  document.addEventListener("dragleave", (e) => {
    if (!e.relatedTarget) dragEnd();
  });
  document.addEventListener(
    "drop",
    guard((e) => {
      if (!dragFiles(e)) return;
      e.preventDefault();
      dragEnd();
      const target = dropTarget();
      if (target === "drop") upload(e.dataTransfer.files);
      else if (target === "pick") enqueue(e.dataTransfer.files);
      else if (target === "pickRevision") {
        if (e.dataTransfer.files.length !== 1)
          throw Error("请选择一个文件作为新版本");
        $("revisionFile").files = e.dataTransfer.files;
        $("revisionFile").dispatchEvent(new Event("change"));
      }
    }),
  );
  on("commitUpload", async () => {
    const kb = value("destination");
    const seen = new Set();
    const tags = split("batchTags").filter((tag) => {
      const key = tag.toLowerCase();
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    if (
      tags.length > 32 ||
      tags.some(
        (tag) => [...tag].length > 64 || /[\x00-\x1f\x7f-\x9f]/.test(tag),
      )
    )
      throw Error("最多填写 32 个标签，每个不超过 64 字，不能含控制字符");
    await exclusive(async () => {
      $("batchTags").disabled = $("destination").disabled = true;
      for (const p of pending) {
        if (p.invalid || p.done) continue;
        p.failed = false;
        p.status = "正在上传";
        updateBatch();
        try {
          const r = await uploadSource(
            p.file,
            { kb, request_id: p.request_id, ...uploadPolicy },
            (status) => {
              p.status = status;
              updateBatch();
            },
            tags,
          );
          p.done = true;
          p.status = r.duplicate
            ? "上传成功，已保留相同内容的独立版本"
            : "上传成功";
        } catch (e) {
          p.failed = true;
          p.status =
            e instanceof TypeError
              ? "无法读取文件或连接失败"
              : e.message.replace(/^input: /, "");
          if ($("app").hidden) break;
        }
      }
      if ($("app").hidden) return;
      await syncLibraries();
      await browse(kb, true);
      if (pending.every((p) => p.done)) {
        $("panel").close();
        notify(
          "已上传 " +
            pending.length +
            " 份资料" +
            (pending.some((p) => p.status.includes("相同"))
              ? "，重复内容已作为独立资料保留"
              : ""),
        );
      }
    });
    updateBatch();
  });
  let revisionTarget, revisionRequest;
  function revisionAction(r) {
    if (r.kind !== "document" || !byId(r.kb)?.edit) return;
    return [
      "上传新版本",
      "up",
      () => {
        revisionTarget = { ...r, ...policy(r.kb) };
        const input = $("revisionFile");
        const format = r.file?.format || r.format;
        const ext = format
          ? "." + format
          : allowedFormats.find((ext) => r.title.toLowerCase().endsWith(ext));
        input.accept = !ext
          ? ".md,.markdown,.txt"
          : [".md", ".markdown"].includes(ext)
            ? ".md,.markdown"
            : ext;
        input.value = "";
        $("revisionName").textContent = "选择新文件或拖放到这里";
        $("revisionFormats").textContent =
          "支持 " + input.accept.replaceAll(",", "、");
        $("replaceCommit").disabled = true;
        $("replaceHint").textContent =
          "更新「" + r.title + "」，保留名称、标签、关联和历史版本。";
        $("replacePlan").textContent = describePlan(byId(r.kb));
        showPanel("replaceVersion", "上传新版本");
      },
    ];
  }
  on("pickRevision", () => $("revisionFile").click());
  on(
    "revisionFile",
    () => {
      const input = $("revisionFile");
      const file = input.files[0];
      $("replaceCommit").disabled = true;
      $("revisionName").textContent = file?.name || "选择新文件或拖放到这里";
      if (!file) return;
      const issue = fileIssue(file);
      if (issue) throw Error(issue);
      if (
        !input.accept
          .split(",")
          .some((ext) => file.name.toLowerCase().endsWith(ext))
      )
        throw Error("请选择与原文格式相符的文件（" + input.accept + "）");
      revisionRequest = random();
      $("replaceCommit").disabled = false;
    },
    "change",
  );
  on("replaceCommit", () =>
    exclusive(async () => {
      const { id, version: expected, kb } = revisionTarget;
      let r;
      try {
        r = await uploadSource(
          $("revisionFile").files[0],
          {
            kb,
            id,
            expected,
            request_id: revisionRequest,
            ocr_revision: revisionTarget.ocr_revision,
            settings_revision: revisionTarget.settings_revision,
          },
          (status) => ($("replaceCommit").textContent = status),
        );
      } finally {
        $("replaceCommit").textContent = "上传新版本";
      }
      $("panel").close();
      await syncLibraries();
      await openItem(r.id, r.version);
      notify("已上传新版本");
    }),
  );
  let uploadPolicy;
  function policy(kb) {
    const { settings_revision, ocr_revision } = byId(kb);
    return { settings_revision, ocr_revision };
  }
  function uploadPlan() {
    uploadPolicy = value("destination")
      ? policy(value("destination"))
      : undefined;
    const l = byId(value("destination"));
    $("uploadPlan").textContent = [
      describePlan(l),
      l?.generator && "按标签向「" + l.generator + "」发送原文节选生成 Wiki",
      l?.embedder && "向「" + l.embedder + "」发送检索片段",
    ]
      .filter(Boolean)
      .join(" · ");
  }
  on("destination", uploadPlan, "change");
  const reparse = retryable();
  async function reparseItem() {
    if ($("app").inert) return;
    const item = ui.item;
    const l = byId(item.kb);
    if (
      !confirm(
        "重新解析「" +
          item.title +
          "」？\n" +
          describePlan(l) +
          "。\n将从原件生成新版本，之前的校对保留在历史版本中。引用旧版本的 Wiki 将暂停显示。",
      )
    )
      return;
    $("app").inert = true;
    notify("正在按知识库策略重新解析…");
    try {
      const res = await checkResponse(
        await fetch("/files/" + item.version + "/reparse", {
          method: "POST",
          headers: {
            Authorization: authorization(),
            "Content-Type": "application/json",
          },
          body: JSON.stringify({
            request_id: reparse.id([
              item.version,
              l.ocr_revision,
              l.settings_revision,
            ]),
            ...policy(l.id),
          }),
        }),
      );
      const next = await res.json();
      await syncLibraries();
      await openItem(next.id, next.version);
      notify("已生成新的解析版本");
    } finally {
      $("app").inert = false;
    }
  }
  return { revisionAction, reparseItem, pick };
}
