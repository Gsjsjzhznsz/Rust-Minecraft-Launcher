/* v0.2.55 外置登录（authlib）账号皮肤拉取（3D 预览数据源补全）：
 *
 * 背景：get_account_skin 只读本地落盘皮肤（离线/微软账号的上传通道），
 * authlib 账号（littleskin.cn 等）从不上传本地 → dataUrl 恒空，3D 预览
 * 永远只剩默认 Steve。authlib 账号游戏内皮肤来自其 Yggdrasil 服务器
 * （启动注入 authlib-injector 指向同源），预览理应同源 —— 拉该账号
 * profile 纹理端点：
 *   GET {authlibServer}/sessionserver/session/minecraft/profile/<uuid>?unsigned=true
 *   （v0.2.56 根因修复：unsigned=false = 签名版 profile，Yggdrasil 服务器
 *    要求 Bearer accessToken（littleskin 实测 401 InvalidCredentials），
 *    前端无令牌 → 恒 401 → dataUrl 恒空 → 3D 预览只剩默认 Steve。
 *    unsigned=true = 公开 profile，无认证即返回 textures（skin url+model+cape），
 *    预览无需签名校验，语义与 authlib-injector 游戏内拉取（unsigned）一致。）
 *
 * HTTP 通道（两条链，直连失败必走第二条）：
 *   1) 前端直连 fetch：演示态（浏览器无 CSP）与开 CORS 的皮肤站可用；
 *      APK 内 CSP 未配置 connect-src（回落 default-src 'self'）会被拦 → 快速失败；
 *   2) 复用后端既有通用代理命令 proxy_icon（Rust reqwest 侧请求，无 CSP/CORS
 *      限制，https ≤2MB → data:<mime>;base64,...）：profile JSON 响应的
 *      Content-Type 非 image/*，代理会把 mime 回落成 image/png —— 只取逗号
 *      后 base64 解码即原文，mime 不参与语义。
 *
 * 缓存：成功结果按 uuid 存模块级 Map（会话内只拉一次；页面经 {#key} 重建
 * 不丢）。失败静默返回 null（不缓存，下次进页重试），调用方回退默认形象，
 * 任何路径都不阻塞 UI / 不抛错。
 */

import { invoke } from "@tauri-apps/api/core";

export type SkinInfo = {
  model: string | null;
  dataUrl: string | null;
  capeUrl: string | null;
};

const FETCH_TIMEOUT_MS = 10_000;

function base64ToUtf8(b64: string): string {
  const bin = atob(b64.replace(/\s+/g, ""));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new TextDecoder("utf-8").decode(bytes);
}

/** 直连 fetch（APK CSP / 皮肤站 CORS 不满足时抛错）→ proxy_icon 后端代理兜底。
 *  返回响应体文本；两条链都失败返回 null。 */
async function httpGetText(url: string): Promise<string | null> {
  try {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), FETCH_TIMEOUT_MS);
    const r = await fetch(url, { signal: ctrl.signal });
    clearTimeout(timer);
    if (r.ok) return await r.text();
  } catch {
    /* CSP/CORS/网络失败 → 代理兜底 */
  }
  try {
    const data = await invoke<string | null>("proxy_icon", { url });
    if (data && data.startsWith("data:")) {
      const comma = data.indexOf(",");
      if (comma > 0) return base64ToUtf8(data.slice(comma + 1));
    }
  } catch {
    /* 两条链都失败 = 静默 */
  }
  return null;
}

/** 图片 → data URL：直连 blob 优先（保持 data:media 类型正确），
 *  CORS/网络失败 → proxy_icon 的 data URL 直用（image/* mime 已透传）。 */
async function fetchImageAsDataUrl(url: string): Promise<string | null> {
  try {
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), FETCH_TIMEOUT_MS);
    const r = await fetch(url, { signal: ctrl.signal });
    clearTimeout(timer);
    if (r.ok) {
      const blob = await r.blob();
      const via = await new Promise<string | null>((resolve) => {
        const fr = new FileReader();
        fr.onload = () => resolve(String(fr.result));
        fr.onerror = () => resolve(null);
        fr.readAsDataURL(blob);
      });
      if (via) return via;
    }
  } catch {
    /* 走代理兜底 */
  }
  try {
    const data = await invoke<string | null>("proxy_icon", { url });
    if (data && data.startsWith("data:image/")) return data;
  } catch {
    /* 静默 */
  }
  return null;
}

type YggProfile = { properties?: { name: string; value: string }[] };
type YggTextures = {
  textures?: {
    SKIN?: { url?: string; metadata?: { model?: string } };
    CAPE?: { url?: string };
  };
};

/** 拉取并解析 authlib profile 纹理；任何一步失败 → null（静默回退默认形象）。 */
async function fetchAuthlibSkinInfo(uuid: string, server: string): Promise<SkinInfo | null> {
  const base = server.trim().replace(/\/+$/, "");
  if (!base || !uuid) return null;
  const nd = uuid.replace(/-/g, "");
  const text = await httpGetText(
    `${base}/sessionserver/session/minecraft/profile/${nd}?unsigned=true`,
  );
  if (!text) return null;
  let tex: YggTextures | null = null;
  try {
    const prof = JSON.parse(text) as YggProfile;
    const prop = Array.isArray(prof.properties)
      ? prof.properties.find((p) => p?.name === "textures")
      : undefined;
    if (prop?.value) tex = JSON.parse(base64ToUtf8(prop.value)) as YggTextures;
  } catch {
    return null;
  }
  const skinUrl = tex?.textures?.SKIN?.url ?? null;
  const capeUrl = tex?.textures?.CAPE?.url ?? null;
  if (!skinUrl && !capeUrl) return null;
  const [skin, cape] = await Promise.all([
    skinUrl ? fetchImageAsDataUrl(skinUrl) : Promise.resolve(null),
    capeUrl ? fetchImageAsDataUrl(capeUrl) : Promise.resolve(null),
  ]);
  // metadata.model：Yggdrasil 语义 "slim"=Alex（3px 臂），其余（"default" 等）= Steve。
  const model = tex?.textures?.SKIN?.metadata?.model === "slim" ? "slim" : "classic";
  return { model: skin ? model : null, dataUrl: skin, capeUrl: cape };
}

const cache = new Map<string, SkinInfo | null>();
const inflight = new Map<string, Promise<SkinInfo | null>>();

/** 会话内只拉一次：成功进缓存；失败不缓存（下次进页重试），恒不抛错。 */
export async function authlibSkinCached(
  uuid: string,
  server: string | null | undefined,
): Promise<SkinInfo | null> {
  if (!server || !uuid) return null;
  const hit = cache.get(uuid);
  if (hit) return hit;
  const running = inflight.get(uuid);
  if (running) return running;
  const p = fetchAuthlibSkinInfo(uuid, server)
    .then((r) => {
      if (r) cache.set(uuid, r);
      return r;
    })
    .catch(() => null)
    .finally(() => inflight.delete(uuid));
  inflight.set(uuid, p);
  return p;
}
