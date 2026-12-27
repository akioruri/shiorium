// User paths missing from the basic workspace smoke test.
import { createRequire } from "node:module";
import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import { setTimeout as delay } from "node:timers/promises";
import assert from "node:assert/strict";
import {
  api,
  mcp,
  library,
  current,
  write,
  configure,
  origin,
  token,
  wait,
  system,
} from "./personal-test-client.mjs";

const { chromium } = createRequire(import.meta.url)("playwright");
const browser = await chromium.launch({ headless: true });
const errors = [];
const outbound = [];
let rejectPassage = true;
const mock = createServer(async (req, res) => {
  let data = "";
  for await (const chunk of req) data += chunk;
  outbound.push(data);
  const input = JSON.parse(data).input?.[0];
  if (
    input === "SearchWithoutVectors" ||
    (rejectPassage && input === "PassageToRetry")
  )
    return res.writeHead(400).end("private provider error");
  res.writeHead(200, { "content-type": "application/json" }).end(
    JSON.stringify(
      req.url.endsWith("embeddings")
        ? {
            data: [{ index: 0, embedding: [1, 0, 0] }],
            usage: { total_tokens: 1 },
          }
        : { choices: [{ message: { content: "测试摘要" } }] },
    ),
  );
});
const newPage = async () => {
  const p = await browser.newPage({ viewport: { width: 1280, height: 840 } });
  p.setDefaultTimeout(12000);
  p.on("pageerror", (e) => errors.push(e.message));
  p.on("dialog", async (d) => {
    await d.accept();
  });
  return p;
};
async function login(p, url = origin) {
  await p.goto("about:blank");
  await p.goto(url);
  await p.fill("#token", token());
  await p.press("#token", "Enter");
  await p.waitForSelector("#app:visible");
}
async function choose(p, title) {
  await p.getByRole("button", { name: title, exact: true }).click();
  await p.waitForFunction(
    (t) => document.querySelector("#headingName").textContent === t,
    title,
  );
}
async function prefs(p) {
  await p.click("#prefs");
  await p
    .locator("#popup")
    .getByText("模型与跨库依赖", { exact: true })
    .click();
  await p.waitForSelector("#settings:visible");
}
try {
  await new Promise((resolve, reject) =>
    mock.once("error", reject).listen(18999, "127.0.0.1", resolve),
  );
  const kb = await library("引用与重试");
  const title = (await current(kb)).title;
  const pinned = await write("create_document", {
    kb,
    title: "采购引用.md",
    body: "# 规则\n\n## 通知\n\n在系统设置中启用审批通知。",
    tags: [],
    tag_mode: "manual",
  });
  const hit = (
    await mcp("search", { kb, query: "如何启用审批通知", kind: "document" })
  ).results[0];
  const doc = await mcp("fetch", { id: pinned.id, version: pinned.version });
  const p = await newPage();
  await login(p, hit.url);
  assert.equal(await p.textContent("#readTitle"), doc.title);
  assert.equal(await p.textContent("#crumb"), title);
  assert.match(await p.textContent("#citation"), /启用审批通知/);
  assert.equal(p.url(), hit.url);
  await p.reload();
  await p.fill("#token", token());
  await p.press("#token", "Enter");
  await p.waitForSelector("#reader:visible");
  assert.equal(p.url(), hit.url);
  await p.click("#back");
  await p.waitForSelector("#browse:visible");
  assert.equal(await p.textContent("#headingName"), title);
  assert.equal(new URL(p.url()).hash, "");
  await login(p, doc.url);
  assert.equal(p.url(), doc.url);
  assert.equal(await p.textContent("#readTitle"), doc.title);
  // Synthetic identity-provider callback. It must restore the citation even
  // when the token endpoint returns after the redirect URL has been cleaned.
  const callback = await newPage();
  const issuer = "https://login.invalid/oidc";
  await callback.route(origin + "/config", async (route) => {
    const config = await (await route.fetch()).json();
    await route.fulfill({ json: { ...config, issuer, client: "dummy-spa" } });
  });
  await callback.route(issuer + "/**", (route) =>
    route.fulfill({
      headers: { "Access-Control-Allow-Origin": origin },
      json: route.request().url().endsWith("/token")
        ? { access_token: token() }
        : {
            issuer,
            authorization_endpoint: issuer + "/authorize",
            token_endpoint: issuer + "/token",
          },
    }),
  );
  await callback.goto(origin);
  await callback.waitForSelector("#signin:visible");
  assert(await callback.locator("#local").isHidden());
  await callback.click("#signin");
  await callback.waitForURL(issuer + "/authorize?*");
  const params = new URL(callback.url()).searchParams;
  assert.equal(params.get("redirect_uri"), origin + "/");
  assert.equal(params.get("resource"), origin + "/mcp");
  await callback.addInitScript(
    (hash) =>
      sessionStorage.setItem(
        "auth",
        JSON.stringify({ state: "expected", verifier: "test", hash }),
      ),
    new URL(hit.url).hash,
  );
  await callback.goto(origin + "/?code=synthetic&state=expected");
  await callback.waitForSelector("#reader:visible");
  assert.equal(callback.url(), hit.url);
  await callback.close();
  await write("update_document", {
    id: pinned.id,
    expected: pinned.version,
    title: doc.title,
    body: "已换版",
    tags: [],
    tag_mode: "manual",
  });
  await login(p, hit.url);
  await p.locator("#status").filter({ hasText: "已过期或不可用" }).waitFor();
  assert(await p.locator("#reader").isHidden());
  await login(p, origin + "/#" + randomUUID() + "@" + randomUUID());
  await p.locator("#status").filter({ hasText: "已过期或不可用" }).waitFor();
  await login(p, origin + "/#invalid");
  await p.locator("#status").filter({ hasText: "引用链接格式无效" }).waitFor();
  console.log(
    "MCP citation, refresh, cross-library back, mock Logto redirect, stale, unavailable and malformed links passed",
  );
  await choose(p, title);
  const json =
    '{"long":9223372036854775807,"decimal":123456789.123456789,"value":1.000E+004,"value":-0}';
  async function editor() {
    await p.click("#new");
    await p.locator("#popup").getByText("新建文档", { exact: true }).click();
    await p.fill("#title", "字面值.json");
    await p.fill("#body", json);
    await p.selectOption("#tagMode", "manual");
  }
  const attempts = [];
  await p.route("**/api/create_document", async (route) => {
    attempts.push(route.request().postDataJSON().request_id);
    if (attempts.length === 1) {
      const response = await route.fetch();
      assert.equal(response.status(), 200);
      await route.abort("failed");
    } else await route.continue();
  });
  await editor();
  await p.click("#save");
  await p.locator("#status").filter({ hasText: "无法连接服务" }).waitFor();
  await p.keyboard.press("Control+s");
  await p.waitForSelector("#reader:visible");
  assert.equal(await p.textContent("#contents pre"), json);
  assert.equal(attempts.length, 2);
  assert.equal(attempts[0], attempts[1]);
  const created = async () =>
    (await api("catalog", { kb, kind: "document" })).results.filter(
      (r) => r.title === "字面值.json",
    );
  assert.equal((await created()).length, 1);
  await p.click("#back");
  await editor();
  await p.click("#save");
  await p.waitForSelector("#reader:visible");
  assert.equal((await created()).length, 2);
  assert.notEqual(attempts[2], attempts[0]);
  await p.close();
  console.log(
    "Lost save response, intentional second save, long numbers, exponents and duplicate JSON keys passed",
  );

  const sensitive = await library("设置竞争");
  const dependency = await library("依赖库");
  const name = (await current(sensitive)).title;
  await configure(sensitive, {
    policy: "review",
    generator: "fake",
    embedder: "vec",
    dependencies: [dependency],
  });
  const a = await newPage(),
    b = await newPage();
  await Promise.all(
    [a, b].map(async (x) => {
      await login(x);
      await choose(x, name);
      await prefs(x);
    }),
  );
  await a.selectOption("#generator", "");
  await a.selectOption("#embedder", "");
  await a.uncheck('#deps input[value="' + dependency + '"]');
  await a.click("#configure");
  await a.waitForSelector("#panel", { state: "hidden" });
  const changed = await current(sensitive);
  assert.equal(changed.generator, null);
  assert.equal(changed.embedder, null);
  const unique = randomUUID();
  await write("create_document", {
    kb: sensitive,
    title: "新原文.md",
    body: unique,
    tags: ["只在本地"],
  });
  await b.selectOption("#policy", "semi");
  await b.click("#configure");
  await b.locator("#status").filter({ hasText: "知识库设置已更改" }).waitFor();
  assert.equal(await b.inputValue("#policy"), "semi");
  assert.equal(await b.inputValue("#generator"), "fake");
  const after = await current(sensitive);
  assert.equal(after.policy, "review");
  assert.equal(after.settings_revision, changed.settings_revision);
  assert.deepEqual(after.dependencies, []);
  assert.equal(after.generator, null);
  assert.equal(after.embedder, null);
  await wait(async () => !(await current(sensitive)).queued);
  await delay(2150);
  assert(!outbound.some((body) => body.includes(unique)));
  await b.click("#close");
  await prefs(b);
  assert.equal(await b.inputValue("#policy"), "review");
  assert.equal(await b.inputValue("#generator"), "");
  assert.equal(await b.inputValue("#embedder"), "");
  assert.equal(
    await b.isChecked('#deps input[value="' + dependency + '"]'),
    false,
  );
  await a.close();
  await b.close();
  console.log(
    "Two windows, stale policy changes, dependency and both model bindings protected, leaked documents 0",
  );
  const queue = await library("向量失败回归");
  const retryTitle = "等待重试-" + queue.slice(0, 8) + ".txt";
  await configure(queue, { embedder: "vec" });
  const problem = await write("create_document", {
    kb: queue,
    title: retryTitle,
    body: "PassageToRetry",
    tags: [],
    tag_mode: "manual",
  });
  const failed = async () =>
    (await system()).embeddingFailures.find(
      (r) => r.version === problem.version,
    );
  await wait(failed);
  const monitor = await newPage();
  await login(monitor);
  await choose(monitor, (await current(queue)).title);
  await monitor.fill("#query", "SearchWithoutVectors");
  await monitor.press("#query", "Enter");
  await monitor
    .locator("#searchWarning")
    .filter({ hasText: "已使用关键词检索" })
    .waitFor();
  await monitor.click("#system");
  const overview = monitor.locator("#serviceOverview");
  const failure = overview
    .locator(".line")
    .filter({ hasText: retryTitle + " · 切片 1" });
  await failure.waitFor();
  assert.match(await failure.textContent(), /输入被拒绝/);
  assert(
    !String(await overview.textContent()).includes("private provider error"),
  );
  await failure.getByRole("button", { name: "查看", exact: true }).click();
  await monitor.waitForSelector("#reader:visible");
  assert.equal(await monitor.textContent("#readTitle"), retryTitle);
  assert.match(await monitor.textContent("#citation"), /PassageToRetry/);
  await monitor.click("#system");
  rejectPassage = false;
  await failure.getByRole("button", { name: "重试", exact: true }).click();
  await wait(
    () =>
      outbound.filter((body) => body.includes("PassageToRetry")).length === 2,
  );
  await wait(async () => !(await failed()));
  await monitor.close();
  await configure(queue, { embedder: null });
  assert.deepEqual(errors, []);
  console.log(
    "Keyword fallback, failure details, exact passage jump and retry from the browser passed",
  );
} finally {
  mock.closeAllConnections();
  mock.close();
  await browser.close();
}
