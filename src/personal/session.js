// Session credentials stay in this module. Only the PKCE verifier and the
// requested citation survive the identity provider redirect.
let token = "";
export const config = await (await fetch("/config")).json();
export const authorization = () => "Bearer " + token;
const $ = (id) => document.getElementById(id);
export const random = () => crypto.randomUUID();
export async function api(name, args = {}) {
  const r = await fetch("/api/" + name, {
    method: "POST",
    headers: {
      Authorization: authorization(),
      "Content-Type": "application/json",
    },
    body: JSON.stringify(args),
  });
  return (await checkResponse(r)).json();
}
export async function checkResponse(r) {
  if (r.status === 401) {
    $("panel").close();
    $("app").hidden = true;
    $("login").hidden = false;
    throw Error("登录已失效，请重新登录");
  }
  if (r.status === 413)
    throw Error(
      (await r.json().catch(() => ({}))).error ||
        "文件超出请求大小限制，请拆分后上传。",
    );
  if (!r.ok)
    throw Error(
      (await r.json().catch(() => ({}))).error || "操作失败 " + r.status,
    );
  return r;
}
export async function fileResponse(version, suffix) {
  return checkResponse(
    await fetch("/files/" + version + "/" + suffix, {
      headers: { Authorization: authorization() },
    }),
  );
}
export const write = (name, args) =>
  api(name, { request_id: random(), ...args });

// Keep one receipt per open form. Edits create a new intent. Discarding or
// completing a form must allow an intentional, identical second submission.
export function retryable() {
  let last;
  return {
    id(payload) {
      const key = JSON.stringify(payload);
      if (last?.key !== key) last = { key, id: random() };
      return last.id;
    },
    reset() {
      last = undefined;
    },
  };
}
export function citation(hash) {
  const id = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
  const match = new RegExp(
    "^#(" + id + ")(?:@(" + id + ")(?:~([0-9]{1,9}))?)?$",
    "i",
  ).exec(hash);
  if (!match) throw Error("引用链接格式无效，请核对资料和版本。");
  return {
    id: match[1],
    version: match[2],
    passage: match[3] === undefined ? undefined : Number(match[3]),
  };
}
export function locationFor(r) {
  return r.id && r.version && !r.repair
    ? "/#" +
        r.id +
        "@" +
        r.version +
        (r.passage?.ordinal != null ? "~" + r.passage.ordinal : "")
    : "/";
}
export async function startLogin({
  changed,
  syncLibraries,
  stats,
  navigate,
  on,
  guard,
  value,
}) {
  async function enter(t) {
    const resume = token && changed() && $("local").hidden === false;
    token = t;
    if (resume) {
      await syncLibraries();
      $("login").hidden = true;
      $("app").hidden = false;
      stats();
      return;
    }
    const destination = location.hash;
    await syncLibraries();
    await navigate(destination);
  }
  $("local").hidden =
    !!config.client || !config.resource.startsWith("http://127.0.0.1:");
  if (config.fixedLogin) {
    $("token").placeholder = "输入 SHIORIUM_LOGIN_KEY";
    $("token").autocomplete = "current-password";
    $("local").querySelector("details").hidden = true;
  }
  $("signin").hidden = !config.client;
  on(
    "local",
    (e) => {
      e.preventDefault();
      const t = value("token");
      $("token").value = "";
      return enter(t);
    },
    "submit",
  );
  async function discovery() {
    const d = await (
      await fetch(
        config.issuer.replace(/\/$/, "") + "/.well-known/openid-configuration",
      )
    ).json();
    if (
      d.issuer !== config.issuer ||
      ![d.authorization_endpoint, d.token_endpoint].every(
        (x) => new URL(x).protocol === "https:",
      )
    )
      throw Error("Logto 服务配置无效");
    return d;
  }
  const common = {
    client_id: config.client,
    redirect_uri: location.origin + "/",
    resource: config.resource,
  };
  on("signin", async () => {
    const d = await discovery(),
      state = random(),
      verifier = random() + random();
    sessionStorage.setItem(
      "auth",
      JSON.stringify({ state, verifier, hash: location.hash }),
    );
    const digest = await crypto.subtle.digest(
      "SHA-256",
      new TextEncoder().encode(verifier),
    );
    const challenge = btoa(String.fromCharCode(...new Uint8Array(digest)))
      .replaceAll("+", "-")
      .replaceAll("/", "_")
      .replaceAll("=", "");
    location.assign(
      d.authorization_endpoint +
        "?" +
        new URLSearchParams({
          ...common,
          state,
          scope: "openid knowledge:read knowledge:write",
          response_type: "code",
          code_challenge: challenge,
          code_challenge_method: "S256",
        }),
    );
  });
  await guard(async () => {
    const params = new URLSearchParams(location.search);
    if (!config.client) return;
    if (params.has("error")) {
      sessionStorage.removeItem("auth");
      history.replaceState(null, "", "/");
      throw Error("Logto 授权未完成，请重新登录");
    }
    if (!params.has("code")) return;
    const a = JSON.parse(sessionStorage.getItem("auth"));
    sessionStorage.removeItem("auth");
    if (!a || a.state !== params.get("state")) throw Error("登录状态不匹配");
    history.replaceState(null, "", "/" + a.hash);
    const d = await discovery();
    const r = await fetch(d.token_endpoint, {
      method: "POST",
      body: new URLSearchParams({
        ...common,
        code: params.get("code"),
        grant_type: "authorization_code",
        code_verifier: a.verifier,
      }),
    });
    if (!r.ok) throw Error("Logto 授权失败");
    await enter((await r.json()).access_token);
  })();
}
