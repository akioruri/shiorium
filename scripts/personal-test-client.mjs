// Shared client for destructive tests on an isolated loopback instance.
import assert from "node:assert/strict";

import { createHmac, randomUUID } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";
assert.equal(process.env.SHIORIUM_MODE, "local");
assert(process.env.SHIORIUM_TEST_SECRET && !process.env.SHIORIUM_LOGIN_KEY);
const port = process.env.SHIORIUM_VERIFY_PORT || "8787";
assert.match(port, /^\d{1,5}$/);
export const origin = "http://127.0.0.1:" + port;
const encode = (x) => Buffer.from(JSON.stringify(x)).toString("base64url");
export function token(scope = "knowledge:read knowledge:write", sub = "owner") {
  const s =
    encode({ alg: "HS256", typ: "JWT" }) +
    "." +
    encode({
      iss: origin + "/test-issuer",
      aud: origin + "/mcp",
      sub,
      scope,
      exp: Math.floor(Date.now() / 1000) + 120,
    });
  return (
    s +
    "." +
    createHmac("sha256", process.env.SHIORIUM_TEST_SECRET)
      .update(s)
      .digest("base64url")
  );
}
export async function request(path, args, options = {}) {
  const response = await fetch(origin + path, {
    method: "POST",
    headers: {
      Authorization: "Bearer " + token(),
      Accept: "application/json, text/event-stream",
      "Content-Type": "application/json",
    },
    body: JSON.stringify(args),
    ...options,
  });
  const text = await response.text();
  if (!response.ok)
    throw Error(path + " " + response.status + " " + text.slice(0, 300));
  return JSON.parse(text);
}
export const api = (op, args = {}) => request("/api/" + op, args);
export const write = (op, args) =>
  api(op, { request_id: randomUUID(), ...args });
export const system = (action = "list", args = {}) =>
  request("/system", { action, ...args });
export async function mcp(name, args) {
  const data = await request("/mcp", {
    jsonrpc: "2.0",
    id: 1,
    method: "tools/call",
    params: { name, arguments: args },
  });
  if (data.error || data.result.isError)
    throw Error(name + " " + JSON.stringify(data).slice(0, 300));
  return data.result.structuredContent;
}
export async function current(kb) {
  const { results } = await api("list_knowledge_bases");
  return results.find((l) => l.id === kb);
}
export const library = async (title) =>
  (
    await write("create_library", {
      title: title + " " + randomUUID().slice(0, 8),
    })
  ).kb;
export async function settings(kb, fields = {}) {
  const { results, models } = await api("list_knowledge_bases");
  const l = results.find((l) => l.id === kb);
  const args = {
    kb,
    expected: l.settings_revision,
    policy: l.policy,
    dependencies: l.dependencies,
    generator: l.generator,
    embedder: l.embedder,
    consent: true,
    ...fields,
  };
  for (const k of ["generator", "embedder"]) {
    args[k + "_target"] =
      models.find((m) => m.name === args[k])?.target ?? null;
  }
  return args;
}
export async function configure(kb, fields) {
  return write("configure", await settings(kb, fields));
}
export async function wait(fn, timeout = 20000) {
  const end = Date.now() + timeout;
  do {
    const result = await fn();
    if (result) return result;
    await delay(200);
  } while (Date.now() < end);
  throw Error("Timeout waiting for " + fn.toString().slice(0, 200));
}
export async function upload(kb, name, body, options = {}) {
  const params = new URLSearchParams({
    kb,
    name,
    request_id: randomUUID(),
    ...options,
  });
  return request("/files?" + params, null, {
    headers: {
      Authorization: "Bearer " + token(),
      "Content-Type": "application/octet-stream",
    },
    body,
  });
}
