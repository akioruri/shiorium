import { authorization, checkResponse, write, retryable } from "./session.js";
export function settingsActions(ui) {
  const {
    $,
    value,
    entry,
    action,
    notify,
    byId,
    syncLibraries,
    showPanel,
    closePanel,
    el,
    on,
    exclusive,
    browse,
    discard,
  } = ui;
  let libraryTarget;
  const save = retryable();
  async function saveSettings(operation, payload) {
    try {
      await write(operation, payload);
    } catch (error) {
      // Keep the current form and its original revision intact. On reopen the
      // user must see the latest bindings, even if no job polling is active.
      await syncLibraries().catch(() => {});
      throw error;
    }
  }
  function settings(l) {
    libraryTarget = l;
    save.reset();
    $("policy").value = l.policy;
    const notices = [];
    for (const k of ["generator", "embedder"]) {
      const select = $(k);
      select.replaceChildren(
        new Option(k === "generator" ? "本地原文摘录" : "关闭", ""),
      );
      for (const m of ui.models.filter((m) => m.kind === k)) {
        const option = new Option(
          m.name + " · " + m.model + " · " + m.endpoint,
          m.name,
        );
        option.targetInfo = m.target;
        select.add(option);
      }
      if (l[k]) {
        const found = Array.from(select.options).find((o) => o.value === l[k]);
        if (!found) {
          const old = new Option(l[k] + " · 暂不可用，保留绑定", l[k]);
          old.targetInfo = l[k + "_target"];
          select.add(old);
          notices.push(
            "「" +
              l[k] +
              "」暂不可用。请检查系统设置中的连接与加密密钥，或明确选择关闭。",
          );
        } else if (
          JSON.stringify(found.targetInfo) !== JSON.stringify(l[k + "_target"])
        ) {
          notices.push(
            "「" + l[k] + "」的服务地址或型号需要重新确认，确认前已暂停外发。",
          );
        }
      }
      select.value = l[k] || "";
    }
    $("bindingNotice").textContent = notices.join(" ");
    $("deps").replaceChildren();
    for (const other of ui.libraries.filter((x) => x.id !== l.id)) {
      const label = el("label"),
        box = el("input");
      box.type = "checkbox";
      box.value = other.id;
      box.checked = l.dependencies.includes(other.id);
      label.append(box, other.title);
      $("deps").append(label, el("br"));
    }
    showPanel("settings", l.title + " · 模型与跨库依赖");
  }
  for (const id of ["configure", "rebuild"])
    on(id, () =>
      exclusive(async () => {
        if (!discard()) return;
        const l = libraryTarget;
        const dependencies = Array.from(
          $("deps").querySelectorAll(":checked"),
          (x) => x.value,
        );
        const expanded = dependencies.some((d) => !l.dependencies.includes(d));
        const payload = {
          kb: l.id,
          expected: l.settings_revision,
          policy: value("policy"),
          dependencies,
          rebuild: id === "rebuild",
        };
        const messages = [];
        for (const k of ["generator", "embedder"]) {
          payload[k] = value(k);
          const option = $(k).selectedOptions[0];
          payload[k + "_target"] = option?.targetInfo ?? null;
          const changed =
            value(k) !== (l[k] || "") ||
            JSON.stringify(payload[k + "_target"]) !==
              JSON.stringify(l[k + "_target"]);
          const rebuild = k === "generator" && (payload.rebuild || changed);
          if (rebuild && l.documents)
            messages.push("将重建全库标签 Wiki，并替换尚未发布的标签任务。");
          if (value(k) && (changed || expanded || rebuild))
            messages.push(
              (k === "generator"
                ? "相关原文及节选"
                : "现有及新增资料切片、单库搜索词") +
                "会发送至「" +
                option.text +
                "」，可能产生费用。",
            );
        }
        if (expanded && (payload.generator || payload.embedder))
          messages.push("允许在整理时引用新增依赖库的资料。");
        if (messages.length && !confirm(messages.join("\n") + "\n确认保存吗？"))
          return;
        payload.consent = messages.length > 0;
        await saveSettings("configure", {
          ...payload,
          request_id: save.id(payload),
        });
        $("panel").close();
        await syncLibraries();
        await browse(l.id, true);
        notify("知识库设置已保存");
      }),
    );
  let services, serviceKind, editingService;
  async function systemRequest(body) {
    const res = await checkResponse(
      await fetch("/system", {
        method: "POST",
        headers: {
          Authorization: authorization(),
          "Content-Type": "application/json",
        },
        body: JSON.stringify(body),
      }),
    );
    return res.json();
  }
  function serviceMessage(message, failed = false) {
    $("serviceResult").textContent = message;
    $("serviceResult").classList.toggle("failed", failed);
  }
  function overview() {
    const { stats, items, storeError, embedError, copied, ready } = services;
    const dest = items.find((x) => x.kind === "s3");
    const count = (k) => items.filter((x) => x.kind === k).length;
    const box = $("serviceOverview");
    box.replaceChildren();
    for (const [label, info, state] of [
      [
        "PostgreSQL",
        "版本 " + stats.db + " · pgvector " + stats.vector,
        "已连接",
      ],
      [
        "原件存储",
        dest?.enabled
          ? dest.bucket +
            " · 已同步 " +
            copied +
            " / " +
            stats.assets +
            " 份原件"
          : "PostgreSQL · " + stats.assets + " 份原件",
        dest?.enabled
          ? storeError
            ? "同步失败，自动重试"
            : "S3 已启用"
          : "本地存储",
      ],
      [
        "文档解析",
        "RapidOCR · " + count("ocr") + " 个增强服务",
        services.rapid ? "本机已安装" : "待安装",
      ],
      [
        "模型连接",
        "LLM " +
          count("generator") +
          " 个 · Embedding " +
          count("embedder") +
          " 个",
        "按库选择",
      ],
      [
        "向量索引",
        "已生成 " + stats.embedded + " / " + stats.total + " 个文本切片",
        services.embeddingFailures.length
          ? services.embeddingFailures[0].total + " 个切片失败"
          : embedError
            ? "任务读取失败，自动重试"
            : "按需生成",
      ],
      [
        "Wiki 任务",
        "排队 " +
          stats.queue +
          " · 待审核 " +
          stats.review +
          " · 失败 " +
          stats.failed,
        "审核与冲突",
      ],
    ]) {
      const row = entry("serviceOverview", label, info);
      row.append(el("small", state.includes("失败") ? "danger" : "", state));
    }
    const errors = {
      input: "输入被拒绝",
      authorization: "检查模型和凭据",
      temporary: "暂时不可用",
      rate_limit: "请求受限",
    };
    for (const failure of services.embeddingFailures) {
      const text = errors[failure.category] || "生成失败";
      const title = failure.title + " · 切片 " + (failure.ordinal + 1);
      const row = entry(
        "serviceOverview",
        title,
        [
          byId(failure.kb)?.title,
          failure.model,
          text,
          "已尝试 " + failure.attempts + " 次",
          failure.next_attempt
            ? "下次重试 " + new Date(failure.next_attempt).toLocaleString()
            : "已暂停",
        ]
          .filter(Boolean)
          .join(" · "),
      );
      row.append(
        action("查看", null, async () => {
          if (!discard()) return;
          $("panel").close();
          await ui.openItem(
            failure.id,
            failure.version,
            false,
            failure.ordinal,
            true,
          );
        }),
        action("重试", null, () =>
          exclusive(async () => {
            if (
              !confirm(
                "将此切片重新发送至「" +
                  failure.model +
                  "」，可能产生费用。继续吗？",
              )
            )
              return;
            services = await systemRequest({
              action: "retry_embedding",
              version: failure.version,
              ordinal: failure.ordinal,
              model: failure.model,
              settings_revision: byId(failure.kb)?.settings_revision,
            });
            overview();
            notify("切片已重新排队");
          }),
        ),
      );
    }
    const foot = el("nav", "foot");
    foot.append(
      el(
        "small",
        "",
        ready
          ? "凭据已启用加密存储"
          : services.unreadable
            ? services.unreadable +
              " 个连接无法解密。请恢复原 SHIORIUM_SETTINGS_KEY 后重启服务，已有绑定将保留。"
            : "保存前需配置 SHIORIUM_SETTINGS_KEY",
      ),
      action("刷新状态", null, loadSystem, "border"),
    );
    box.append(foot);
  }
  function serviceDetails() {
    const s3 = serviceKind === "s3";
    const c = services.items.find(
      (x) => x.kind === serviceKind && (s3 || x.name === value("serviceList")),
    );
    editingService = c;
    const managed = !!c?.managed;
    const ocr = serviceKind === "ocr";
    $("pickerTitle").textContent = ocr ? "增强服务" : "模型连接";
    $("ocrInfo").hidden = !ocr;
    $("ocrEngine").value = c?.engine || "mistral";
    $("ocrEngine").disabled = !!c;
    $("ocrAuth").value = c?.auth || "bearer";
    $("servicePicker").hidden = s3;
    $("modelInfo").hidden = s3;
    $("bucketInfo").hidden = $("mirrorInfo").hidden = !s3;
    $("dimensionInfo").hidden = serviceKind !== "embedder";
    for (const [id, key] of Object.entries({
      serviceName: "name",
      serviceModel: "model",
      serviceEndpoint: "endpoint",
      serviceBucket: "bucket",
      serviceRegion: "region",
      serviceAccess: "access",
      serviceDims: "dimensions",
    })) {
      const input = $(id);
      input.value = c?.[key] ?? (key === "region" ? "us-east-1" : "");
      input.disabled = managed || (!s3 && !!c);
    }
    $("serviceEndpoint").placeholder = s3
      ? "https://s3.example.com"
      : "https://api.example.com/v1";
    $("serviceEnabled").checked = !!c?.enabled;
    $("secretTitle").textContent = s3 ? "Secret Access Key" : "API Key";
    $("serviceSecret").value = "";
    $("serviceSecret").disabled = managed;
    $("serviceSecret").placeholder = c ? "已配置，留空保留原密钥" : "输入密钥";
    $("serviceHelp").textContent = managed
      ? "由环境变量管理。可新建连接使用其他模型。"
      : s3
        ? "启用后会将现有及新增的可见二进制原件同步至此存储桶，保留数据库副本。测试会写入、读回并删除临时对象。"
        : "测试会向 OpenAI 兼容接口发送固定短文本，可能产生少量费用。保存后在知识库的「管理 → 模型与跨库依赖」中启用。更换服务或模型请新建连接。";
    $("serviceModel").parentElement.hidden = false;
    $("serviceSecret").parentElement.hidden = false;
    $("serviceName").placeholder = ocr ? "如 合同识别" : "如 本地知识助手";
    if (ocr) renderEngine(!c);
    $("probe").disabled = managed;
    $("removeService").hidden = !c || managed;
    $("persist").disabled = managed || !services.ready;
    serviceMessage(
      c?.readable === false
        ? "凭据无法解密，请恢复原 SHIORIUM_SETTINGS_KEY 后重启服务。"
        : "",
      c?.readable === false,
    );
  }
  function serviceTab(kind, selected) {
    serviceKind = kind;
    $("panel").scrollTop = 0;
    for (const b of $("serviceTabs").children)
      b.setAttribute("aria-pressed", String(b.dataset.kind === kind));
    $("serviceTitle").textContent = {
      overview: "运行概览",
      generator: "语言模型",
      embedder: "向量模型",
      s3: "对象存储",
      ocr: "文档解析",
    }[kind];
    $("localEngine").hidden = kind !== "ocr";
    $("rapidStatus").textContent = services.rapid
      ? "本机已安装 · PP-OCRv6 Small"
      : "未检测到本地模型或运行库";
    $("rapidResult").textContent = "";
    $("serviceOverview").hidden = kind !== "overview";
    $("serviceForm").hidden = kind === "overview";
    $("serviceSecret").value = "";
    serviceMessage("");
    if (kind === "overview") return overview();
    const options = services.items
      .filter((x) => x.kind === kind)
      .map(
        (x) =>
          new Option(
            x.name +
              " · " +
              (engineTitle[x.engine] || x.model) +
              (x.readable === false ? " · 无法解密" : ""),
            x.name,
          ),
      );
    $("serviceList").replaceChildren(...options, new Option("＋ 新建连接", ""));
    if (selected) $("serviceList").value = selected;
    serviceDetails();
  }
  async function loadSystem() {
    services = await systemRequest({ action: "list" });
    showPanel("connections", "系统设置");
    serviceTab("overview");
    $("serviceTabs").firstElementChild.focus();
  }
  on("system", loadSystem);
  for (const b of $("serviceTabs").children)
    b.onclick = () => serviceTab(b.dataset.kind);
  on("serviceList", serviceDetails, "change");
  on("serviceForm", () => serviceMessage(""), "input");
  $("panel").addEventListener("close", () => {
    $("serviceSecret").value = "";
  });
  async function submitService(action) {
    await exclusive(async () => {
      const s3 = serviceKind === "s3";
      const args = {
        action,
        kind: serviceKind,
        engine: value("ocrEngine"),
        auth: value("ocrAuth"),
        name: value("serviceName").trim(),
        endpoint: value("serviceEndpoint"),
        model: value("serviceModel"),
        dimensions: Number(value("serviceDims")),
        bucket: value("serviceBucket"),
        region: value("serviceRegion"),
        access: value("serviceAccess"),
        secret: value("serviceSecret"),
        enabled: $("serviceEnabled").checked,
        revision: editingService?.revision,
      };
      serviceMessage(action === "test" ? "正在测试连接…" : "正在保存…");
      try {
        const result = await systemRequest(args);
        if (action === "test")
          serviceMessage(
            s3
              ? "连接成功，已验证写入、读取与删除。"
              : serviceKind === "ocr"
                ? "连接成功，测试图片已返回文字。"
                : serviceKind === "embedder"
                  ? "连接成功，向量维度校验通过。"
                  : "连接成功，模型已响应。",
          );
        else {
          services = result;
          serviceTab(serviceKind, args.name);
          await syncLibraries();
          serviceMessage("配置已保存");
        }
      } catch (e) {
        serviceMessage(e.message.replace(/^input: /, ""), true);
      }
    });
  }
  on("probe", () => submitService("test"));
  on(
    "serviceForm",
    (e) => {
      e.preventDefault();
      return submitService("save");
    },
    "submit",
  );

  on("removeService", async () => {
    if (
      !editingService ||
      !confirm(
        serviceKind === "s3"
          ? "移除 S3 连接并停止同步？已写入的远端对象将保留。"
          : "移除连接「" + editingService.name + "」？",
      )
    )
      return;
    await exclusive(async () => {
      services = await systemRequest({
        action: "remove",
        kind: serviceKind,
        name: editingService.name,
        revision: editingService.revision,
      });
      serviceTab(serviceKind);
      await syncLibraries();
      serviceMessage("连接已移除");
    });
  });

  const engineTitle = {
    mistral: "Mistral OCR",
    paddle: "PaddleOCR",
    paddle_vl: "PaddleOCR-VL",
  };
  const strategyNames = {
    native: "仅原生解析",
    auto: "自动增强",
    priority: "增强优先",
    force: "强制识别",
  };
  function renderEngine(reset) {
    const engine = value("ocrEngine");
    const mistral = engine === "mistral";
    if (reset) {
      $("serviceEndpoint").value = mistral
        ? "https://api.mistral.ai/v1/ocr"
        : "http://127.0.0.1:8080/" +
          (engine === "paddle" ? "ocr" : "layout-parsing");
      $("serviceModel").value = mistral ? "mistral-ocr-latest" : "";
      $("ocrAuth").value = mistral ? "bearer" : "none";
      $("serviceSecret").value = "";
    }
    $("ocrAuth").disabled = mistral || !!editingService;
    $("serviceModel").parentElement.hidden = !mistral;
    $("serviceSecret").parentElement.hidden = value("ocrAuth") === "none";
    $("serviceEndpoint").placeholder = "完整识别接口地址";
    $("serviceHelp").textContent =
      "测试仅发送样图。使用前需逐库授权。" +
      (mistral ? "调用可能按页收费。" : "支持自托管服务。");
  }
  on("ocrEngine", () => renderEngine(true), "change");
  on(
    "ocrAuth",
    () => {
      $("serviceSecret").value = "";
      renderEngine(false);
    },
    "change",
  );
  on("rapidTest", () =>
    exclusive(async () => {
      $("rapidResult").textContent = "正在加载模型并识别样图…";
      try {
        const result = await systemRequest({ action: "local_test" });
        $("rapidResult").textContent =
          "自检通过 · 识别结果为 " + result.text.replace(/\s+/g, " ");
      } catch (e) {
        $("rapidResult").textContent = e.message.replace(/^input: /, "");
      }
    }),
  );

  function describePlan(l) {
    if (!l) return "";
    if (l.ocr_mode === "native") return "仅提取原文，不使用 OCR";
    return (
      strategyNames[l.ocr_mode] +
      " · " +
      (l.ocr_service
        ? "可向「" + l.ocr_service + "」发送页面图片"
        : "本机 RapidOCR")
    );
  }
  function parseMode() {
    return document.querySelector('[name="parseMode"]:checked').value;
  }
  function selectedParser() {
    return services.items.find(
      (s) => s.kind === "ocr" && s.name === value("parseService"),
    );
  }
  function refreshMode() {
    const mode = parseMode();
    const current = mode === "native" ? null : selectedParser();
    const unreadable = current?.readable === false;
    $("parseOptions").hidden = mode === "native";
    $("ocrConsent").checked = false;
    $("ocrConsentRow").hidden = !current || unreadable;
    if (current && !unreadable) {
      const when = {
        force: "每一页",
        priority: "没有文字层的页面",
        auto: "本机未识别或置信度低于 85% 的页面",
      }[mode];
      $("ocrConsentText").textContent =
        "允许此库将" +
        when +
        "的图片发送至 " +
        current.endpoint +
        "，调用可能产生费用。";
    }
    const missing = mode === "priority" && !current;
    $("saveParse").disabled = missing || unreadable;
    $("parseHint").textContent = unreadable
      ? "此服务的凭据无法解密，请核对原设置密钥，或选择其他解析方式。"
      : missing
        ? "请选择或添加一个增强服务。"
        : "适用于新上传和手动重新解析的 PDF、文档、幻灯片与图片。表格和纯文本保留原生解析。";
  }
  async function openParsing(l, mode = l.ocr_mode, selected = l.ocr_service) {
    const all = await systemRequest({ action: "list" });
    services = all;
    libraryTarget = l;
    $("parseScope").textContent = l.title;
    document.querySelector('[name="parseMode"][value="' + mode + '"]').checked =
      true;
    const options = all.items
      .filter((x) => x.kind === "ocr")
      .map(
        (x) =>
          new Option(
            x.name +
              " · " +
              engineTitle[x.engine] +
              (x.readable === false ? " · 无法解密" : ""),
            x.name,
          ),
      );
    $("parseService").replaceChildren(
      new Option("不外发 · 仅使用本机 RapidOCR", ""),
      ...options,
    );
    $("parseService").value = options.some((o) => o.value === selected)
      ? selected
      : "";
    refreshMode();
    showPanel("parseSettings", "文档解析策略");
  }
  on("parseShortcut", () => openParsing(byId(ui.activeKB)));
  on(
    "parseSettings",
    (e) => {
      if (e.target.id !== "ocrConsent") refreshMode();
    },
    "change",
  );
  on("cancelParse", closePanel);
  on("setupParser", () => {
    showPanel("connections", "系统设置");
    $("returnParse").hidden = false;
    serviceTab("ocr", value("parseService"));
  });
  on("returnParse", () =>
    openParsing(
      libraryTarget,
      parseMode(),
      serviceKind === "ocr" && editingService
        ? editingService.name
        : value("parseService"),
    ),
  );
  on("saveParse", () =>
    exclusive(async () => {
      const l = libraryTarget,
        mode = parseMode(),
        svc = mode === "native" ? null : selectedParser();
      if (svc && !$("ocrConsent").checked)
        throw Error("请确认此知识库的页面外发授权");
      await saveSettings("configure_ocr", {
        kb: l.id,
        mode,
        service: svc?.name,
        service_revision: svc?.revision,
        consent: !!svc && $("ocrConsent").checked,
        expected: l.ocr_revision,
      });
      $("panel").close();
      await syncLibraries();
      notify("已更新「" + l.title + "」的解析策略");
    }),
  );
  return { settings, openParsing, describePlan };
}
