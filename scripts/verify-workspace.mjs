// Run against a disposable owner instance only. No external services required.
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp } from "node:fs/promises";
import { setTimeout as delay } from "node:timers/promises";
import assert from "node:assert/strict";

const { chromium } = createRequire(import.meta.url)("playwright");
assert.equal(process.env.SHIORIUM_MODE, "local");
assert(
  process.env.SHIORIUM_TEST_SECRET && !process.env.SHIORIUM_LOGIN_KEY,
  "Use a local test instance with SHIORIUM_TEST_SECRET",
);
const port = process.env.SHIORIUM_VERIFY_PORT || "8787";
assert.match(port, /^\d{1,5}$/);
const bind = "127.0.0.1:" + port;
const origin = "http://" + bind;
const env = {
  ...process.env,
  SHIORIUM_BIND: bind,
  SHIORIUM_POLICY: "fixtures/access.json",
};
function credential(args) {
  return execFileSync("target/debug/shiorium", args, {
    env,
    encoding: "utf8",
  }).trim();
}
const token = credential(["personal", "token", "owner"]);
const captures = await mkdtemp("target/workspace-test-");
const api = async (op, args) => {
  const r = await fetch(origin + "/api/" + op, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      authorization: "Bearer " + token,
    },
    body: JSON.stringify({ request_id: randomUUID(), ...args }),
  });
  const d = await r.json();
  if (!r.ok) throw Error(JSON.stringify(d));
  return d;
};
async function verify() {
  const title = "产品验收" + randomUUID().slice(0, 8);
  const { kb } = await api("create_library", { title });
  const lib = (await api("list_knowledge_bases")).results.find(
    (l) => l.id === kb,
  );
  await api("configure", {
    kb,
    expected: lib.settings_revision,
    dependencies: [],
    policy: "review",
  });
  const doc = await api("create_document", {
    kb,
    title: "采购流程.md",
    body: "审批标准为一万元",
    tags: ["采购"],
  });
  await api("create_document", {
    kb,
    title: "调研纪要.md",
    body: "原文测试",
    tags: ["采购", "访谈"],
  });
  const manual = await api("create_page", {
    kb,
    title: "采购核对页",
    body: "原有制度",
    sources: [doc.version],
  });
  await api("update_document", {
    id: doc.id,
    expected: doc.version,
    title: "采购流程.md",
    body: "审批标准为两万元",
    tags: ["采购"],
  });
  await api("create_document", {
    kb,
    title: "其他.md",
    body: "采购文件",
    tag_mode: "manual",
  });
  for (let i = 0; i < 80; i++) {
    const { results } = await api("tasks", { kb });
    if (
      results.some((task) => task.topic === "采购" && task.state === "review")
    )
      break;
    if (i === 79) throw Error("Timed out waiting for the review fixture");
    await delay(250);
  }
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({
    viewport: { width: 1280, height: 840 },
  });
  const errors = [];
  page.on("pageerror", (e) => {
    errors.push(e.message);
    console.error(e.message);
  });
  page.on("response", (r) => {
    if (r.status() >= 400)
      errors.push(r.status() + " " + new URL(r.url()).pathname);
  });
  page.setDefaultTimeout(15000);
  const shot = async (n) =>
    page.screenshot({ path: captures + "/" + n + ".png" });
  try {
    await page.goto(origin);
    await page.fill("#token", token);
    await page.press("#token", "Enter");
    await page.getByRole("button", { name: title, exact: true }).click();
    await page.waitForFunction(
      (t) => document.querySelector("#headingName").textContent === t,
      title,
    );
    await page.click("#topics");
    await page.locator(".topicName").filter({ hasText: "采购" }).waitFor();
    await shot("topics");
    await page.locator(".topicName").filter({ hasText: "采购" }).click();
    await page.waitForFunction(
      () => document.querySelectorAll(".record").length === 2,
    );
    await page.fill("#query", "审批");
    await page.waitForFunction(
      () => document.querySelectorAll(".record").length === 1,
    );
    await page.fill("#query", "");
    await page.waitForFunction(
      () => document.querySelectorAll(".record").length === 2,
    );
    await page.click("#clearTag");
    await page.waitForFunction(
      () => document.querySelectorAll(".record").length === 3,
    );
    await page.click("#inbox");
    await page.locator(".reviewCard").first().waitFor();
    const card = page
      .locator(".reviewCard")
      .filter({ hasText: "采购流程.md" })
      .first();
    await card.locator("summary").first().click();
    await card.locator("summary").filter({ hasText: "采购流程.md" }).click();
    await card.getByText("审批标准为两万元", { exact: true }).waitFor();
    await shot("review");
    await card.getByText("编辑草稿").click();
    await card.locator("textarea").fill("人工核对的内容");
    await card.getByText("批准发布").click();
    await page.getByText("已发布「采购」").waitFor();
    await page.click('[data-group="repair"]');
    await page
      .locator("#queue summary")
      .filter({ hasText: "对照旧版" })
      .first()
      .click();
    await page
      .locator("#queue pre")
      .filter({ hasText: "审批标准为一万元" })
      .first()
      .waitFor();
    await page.getByText("核对并编辑").click();
    await page.waitForSelector("#repairNotice");
    assert.equal(await page.inputValue("#body"), "原有制度");
    await page.fill("#body", "核对后为两万元");
    await page.click("#save");
    await page.waitForSelector("#reader:visible");
    assert.equal(
      (await api("fetch", { id: manual.id })).text,
      "核对后为两万元",
    );
    await page.click("#back");
    await page
      .locator(".fileName button")
      .filter({ hasText: "其他.md" })
      .first()
      .click();
    await page.click("#edit");
    assert.equal(await page.inputValue("#tagMode"), "manual");
    await page.selectOption("#tagMode", "auto");
    await page.click("#save");
    await page.waitForSelector("#reader:visible");
    await page.click("#more");
    await page.locator("#popup").getByText("报告冲突", { exact: true }).click();
    await page.selectOption("#conflictDoc", { index: 1 });
    await page.fill("#conflictReason", "测试冲突");
    await page.click("#submitConflict");
    await page.waitForSelector("#panel", { state: "hidden" });
    await page.click("#inbox");
    await page.click('[data-group="conflict"]');
    await page
      .locator("#queue")
      .getByText("测试冲突", { exact: true })
      .waitFor();
    await page.click("#close");
    await page.click("#back");
    await page.click("#upload");
    await page.setInputFiles("#file", [
      {
        name: "甲.md",
        mimeType: "text/markdown",
        buffer: Buffer.from("一号采购收据"),
      },
      {
        name: "乙.md",
        mimeType: "text/markdown",
        buffer: Buffer.from("二号采购收据"),
      },
    ]);
    await page.fill("#batchTags", " 批次，ERP,erp ");
    await shot("batch");
    await page.click("#commitUpload");
    await page.waitForSelector("#panel", { state: "hidden" });
    const result = (await api("catalog", { kb, kind: "document", tag: "erp" }))
      .results;
    assert.equal(result.length, 2);
    assert.deepEqual(result[0].tags, ["批次", "ERP"]);
    await page.setViewportSize({ width: 390, height: 844 });
    await shot("mobile");
    await page.click("#menu");
    await page.click("#topics");
    await page.locator(".topicName").first().waitFor();
    await shot("mobile-topics");
    assert(
      await page
        .locator("#panel")
        .evaluate((x) => x.scrollWidth <= x.clientWidth + 1),
    );
    await page.click("#close");
    await page.click("#menu");
    await page.click("#inbox");
    await page.locator(".reviewCard").first().waitFor();
    await shot("mobile-audit");
    assert(
      await page
        .locator("#panel")
        .evaluate((x) => x.scrollWidth <= x.clientWidth + 1),
    );
    await page.click("#close");
    await page.click("#upload");
    await shot("mobile-upload");
    assert(
      await page
        .locator("#panel")
        .evaluate((x) => x.scrollWidth <= x.clientWidth + 1),
    );
    await page.setViewportSize({ width: 1280, height: 840 });
    await page.goto(origin);
    const ro = credential(["test-token", "owner"]);
    await page.fill("#token", ro);
    await page.press("#token", "Enter");
    await page.getByRole("button", { name: title, exact: true }).click();
    await page.waitForFunction(
      (t) => document.querySelector("#headingName").textContent === t,
      title,
    );
    for (const el of ["#newkb", "#system", "#new", "#upload", "#prefs"])
      assert(await page.locator(el).isHidden(), el);
    await page
      .locator(".fileName button")
      .filter({ hasText: "采购流程.md" })
      .first()
      .click();
    await page.waitForSelector("#reader:visible");
    for (const el of ["#edit", "#more"])
      assert(await page.locator(el).isHidden(), el);
    await page.click("#history");
    await page.locator("#versions .line").first().waitFor();
    assert.equal(await page.locator("#versions button").count(), 0);
    await page.locator("#versions summary").last().click();
    await page
      .locator("#versions pre")
      .filter({ hasText: "审批标准为一万元" })
      .waitFor();
    await shot("readonly-history");
    assert.deepEqual(errors, []);
    console.log(
      "Workspace upload, tags, review, source comparison, conflicts, read-only history and mobile layout passed",
      captures,
    );
  } catch (e) {
    await shot("error");
    console.error("Screenshots in", captures);
    throw e;
  } finally {
    await browser.close();
  }
}
await verify();
