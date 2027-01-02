/* 国际化语言系统（i18n Engine）
   - 支持 跟随系统 (auto) + 简体中文 / 繁體中文 / English / 日本語 / 한국어 / Tiếng Việt / Русский / Español
   - 零刷新实时切换：WeakMap 记录 DOM 原始中文源文本，切换语言即时重绘，不丢失页面状态
   - 双向 API：兼容全站自动 DOM 翻译 + Svelte 5 响应式 t() / i18nState / formatDateTime / formatNumber */

import {
  LANG_OPTIONS,
  VALID_PREFS,
  type LangOption,
  type LangPref,
  type LocalePack,
  type ResolvedLang,
} from "./i18n/types";
import { enPack } from "./i18n/locales/en";
import { zhTwPack, convertScToTc } from "./i18n/locales/zh-TW";
import { jaPack } from "./i18n/locales/ja";
import { koPack } from "./i18n/locales/ko";
import { viPack } from "./i18n/locales/vi";
import { ruPack } from "./i18n/locales/ru";
import { esPack } from "./i18n/locales/es";
import { EN_EXTENDED_DICT, EN_EXTENDED_PATTERNS, PHRASE_GLOSSARY_EN } from "./i18n/locales/en-extended";
import { EXTRA_LOCALE_DICTS, EXTRA_LOCALE_PATTERNS } from "./i18n/locales/extra-locales";

export type { LangPref, ResolvedLang, LangOption };
export { LANG_OPTIONS };

// 兼容旧版导出名
export type Lang = LangPref;
export const LANGS: { id: LangPref; label: string; subLabel: string }[] = LANG_OPTIONS.map((o) => ({
  id: o.id,
  label: o.nativeName,
  subLabel: o.subLabel,
}));

const STORAGE_KEY = "quartz.lang";

function mergePack(base: LocalePack, extraDict?: Record<string, string>, extraPatterns?: LocalePack["patterns"]): LocalePack {
  if (!extraDict && !extraPatterns) return base;
  return {
    dict: extraDict ? { ...base.dict, ...extraDict } : base.dict,
    patterns: extraPatterns ? [...base.patterns, ...extraPatterns] : base.patterns,
  };
}

const mergedEnPack: LocalePack = mergePack(enPack, EN_EXTENDED_DICT, EN_EXTENDED_PATTERNS);

const PACKS: Partial<Record<ResolvedLang, LocalePack>> = {
  "zh-TW": zhTwPack,
  en: mergedEnPack,
  ja: mergePack(jaPack, EXTRA_LOCALE_DICTS.ja, EXTRA_LOCALE_PATTERNS.ja),
  ko: mergePack(koPack, EXTRA_LOCALE_DICTS.ko, EXTRA_LOCALE_PATTERNS.ko),
  vi: mergePack(viPack, EXTRA_LOCALE_DICTS.vi, EXTRA_LOCALE_PATTERNS.vi),
  ru: mergePack(ruPack, EXTRA_LOCALE_DICTS.ru, EXTRA_LOCALE_PATTERNS.ru),
  es: mergePack(esPack, EXTRA_LOCALE_DICTS.es, EXTRA_LOCALE_PATTERNS.es),
};

const CJK_RE = /[\u4e00-\u9fff]/;
const COMPOUND_SEPS = [" · ", " — ", " | ", " / ", "：", ": "] as const;

export function detectSystemLang(): ResolvedLang {
  if (typeof navigator === "undefined") return "zh-CN";
  const candidates = Array.isArray(navigator.languages) && navigator.languages.length
    ? navigator.languages
    : [navigator.language || "zh-CN"];
  for (const raw of candidates) {
    const tag = (raw || "").toLowerCase();
    if (!tag) continue;
    if (tag.startsWith("zh")) {
      if (tag.includes("hans")) return "zh-CN";
      if (tag.includes("hant") || tag.includes("tw") || tag.includes("hk") || tag.includes("mo")) {
        return "zh-TW";
      }
      return "zh-CN";
    }
    if (tag.startsWith("ja")) return "ja";
    if (tag.startsWith("ko")) return "ko";
    if (tag.startsWith("vi")) return "vi";
    if (tag.startsWith("ru")) return "ru";
    if (tag.startsWith("es")) return "es";
    if (tag.startsWith("en")) return "en";
  }
  return "en";
}

function readStoredPref(): LangPref {
  if (typeof localStorage === "undefined") return "auto";
  const raw = localStorage.getItem(STORAGE_KEY);
  if (!raw) return "auto";
  if (raw === "zh") return "zh-CN"; // 迁移旧值
  if (VALID_PREFS.has(raw as LangPref)) return raw as LangPref;
  return "auto";
}

export function resolveLang(pref: LangPref): ResolvedLang {
  return pref === "auto" ? detectSystemLang() : pref;
}

const initialPref = readStoredPref();
export const i18nState = $state<{
  pref: LangPref;
  lang: ResolvedLang;
}>({
  pref: initialPref,
  lang: resolveLang(initialPref),
});

export function getLang(): LangPref {
  return i18nState.pref;
}

export function getResolvedLang(): ResolvedLang {
  return i18nState.lang;
}

export function getSystemLocaleTag(): string {
  if (typeof navigator === "undefined") return "zh-CN";
  if (Array.isArray(navigator.languages) && navigator.languages.length && navigator.languages[0]) {
    return navigator.languages[0];
  }
  return navigator.language || "zh-CN";
}

export function getLangLabel(lang: ResolvedLang): string {
  return LANG_OPTIONS.find((o) => o.id === lang)?.nativeName ?? lang;
}

function applyPack(key: string, pack: LocalePack): string | null {
  if (pack.dict[key] !== undefined) return pack.dict[key];
  for (const p of pack.patterns) {
    if (p.re.test(key)) return key.replace(p.re, p.to);
  }
  return null;
}

function applyEnglishGlossary(text: string): string {
  if (!CJK_RE.test(text)) return text;
  let out = text;
  for (const [src, dst] of PHRASE_GLOSSARY_EN) {
    if (out.includes(src)) {
      out = out.replaceAll(src, dst);
      if (!CJK_RE.test(out)) break;
    }
  }
  return out.replace(/\s{2,}/g, " ").trim();
}

function translateCompound(key: string, pack: LocalePack, fallbackEn: boolean): string | null {
  for (const sep of COMPOUND_SEPS) {
    if (!key.includes(sep)) continue;
    const parts = key.split(sep);
    if (parts.length < 2 || parts.length > 6) continue;
    let changed = false;
    const outSep = sep === "：" ? ": " : sep;
    const translated = parts.map((part) => {
      const tPart = part.trim();
      if (!tPart) return part;
      const direct = applyPack(tPart, pack) ?? (fallbackEn ? applyPack(tPart, mergedEnPack) : null);
      if (direct !== null) {
        changed = true;
        return direct;
      }
      if (fallbackEn && CJK_RE.test(tPart)) {
        const gloss = applyEnglishGlossary(tPart);
        if (gloss !== tPart) {
          changed = true;
          return gloss;
        }
      }
      return tPart;
    });
    if (changed) return translated.join(outSep);
  }
  return null;
}

export function translateString(raw: string, lang: ResolvedLang = i18nState.lang): string {
  if (lang === "zh-CN" || !raw) return raw;
  const lead = raw.match(/^\s*/)?.[0] ?? "";
  const trail = raw.match(/\s*$/)?.[0] ?? "";
  const key = raw.trim();
  if (!key) return raw;

  const pack = PACKS[lang];
  // Tier 1: 目标语言精确词典 + 动态正则
  if (pack) {
    const hit = applyPack(key, pack);
    if (hit !== null) return lead + hit + trail;
  }

  // 繁體中文：未命中詞典的長句/動態文案走簡繁字表轉換，保證 100% 繁體體驗
  if (lang === "zh-TW") {
    return lead + convertScToTc(key) + trail;
  }

  // Tier 1b: 非英语外语回退至全量英文扩展词典/正则
  if (lang !== "en") {
    const enHit = applyPack(key, mergedEnPack);
    if (enHit !== null) return lead + enHit + trail;
  }

  // Tier 2: 复合分隔符拆分递归翻译（" · " / " — " / "：" / " / "）
  if (pack) {
    const comp = translateCompound(key, pack, true);
    if (comp !== null) return lead + comp + trail;
  }

  // Tier 3: 最长匹配词表兜底，彻底消除动态/后端中文漏网
  if (CJK_RE.test(key)) {
    const gloss = applyEnglishGlossary(key);
    if (gloss !== key) return lead + gloss + trail;
  }

  return raw;
}

/** 顯式響應式翻譯函數，支持 {name} 插值。 */
export function t(key: string, vars?: Record<string, string | number>): string {
  let out = translateString(key, i18nState.lang);
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      out = out.replaceAll(`{${k}}`, String(v));
    }
  }
  return out;
}

export function formatDateTime(epochSeconds: number): string {
  try {
    return new Intl.DateTimeFormat(i18nState.lang, {
      dateStyle: "short",
      timeStyle: "medium",
    }).format(new Date(epochSeconds * 1000));
  } catch {
    return new Date(epochSeconds * 1000).toLocaleString();
  }
}

export function formatNumber(n: number): string {
  try {
    return new Intl.NumberFormat(i18nState.lang).format(n);
  } catch {
    return String(n);
  }
}

/* ============ 零刷新 DOM 源文本追蹤與實時翻譯引擎 ============ */

const TRANSLATABLE_ATTRS = ["placeholder", "title", "aria-label", "alt", "data-tooltip"] as const;
const sourceTextMap = new WeakMap<Text, { src: string; lastOut: string }>();
const sourceAttrMap = new WeakMap<Element, Map<string, { src: string; lastOut: string }>>();

let observerInstalled = false;
let applyingDom = false;

function shouldSkip(el: Element | null): boolean {
  if (!el) return false;
  return (
    ["SCRIPT", "STYLE", "TEXTAREA", "CODE", "PRE"].includes(el.tagName) ||
    !!el.closest("[data-no-i18n]")
  );
}

function processTextNode(node: Text, lang: ResolvedLang) {
  if (shouldSkip(node.parentElement)) return;
  const cur = node.nodeValue ?? "";
  let rec = sourceTextMap.get(node);
  if (!rec) {
    rec = { src: cur, lastOut: cur };
    sourceTextMap.set(node, rec);
  } else if (cur !== rec.lastOut) {
    // Svelte 響應式更新了節點文本，刷新源文本
    rec.src = cur;
  }
  const next = translateString(rec.src, lang);
  rec.lastOut = next;
  if (cur !== next) {
    node.nodeValue = next;
  }
}

function processElementAttrs(el: Element, lang: ResolvedLang) {
  if (shouldSkip(el)) return;
  let attrRecords = sourceAttrMap.get(el);
  for (const attr of TRANSLATABLE_ATTRS) {
    const cur = el.getAttribute(attr);
    if (cur === null) continue;
    if (!attrRecords) {
      attrRecords = new Map();
      sourceAttrMap.set(el, attrRecords);
    }
    let rec = attrRecords.get(attr);
    if (!rec) {
      rec = { src: cur, lastOut: cur };
      attrRecords.set(attr, rec);
    } else if (cur !== rec.lastOut) {
      rec.src = cur;
    }
    const next = translateString(rec.src, lang);
    rec.lastOut = next;
    if (cur !== next) {
      el.setAttribute(attr, next);
    }
  }
}

function walkSubtree(root: Node, lang: ResolvedLang) {
  if (root.nodeType === Node.TEXT_NODE) {
    processTextNode(root as Text, lang);
    return;
  }
  if (!(root instanceof Element) && !(root instanceof Document)) return;
  const rootEl = root instanceof Document ? root.body : root;
  if (!rootEl || shouldSkip(rootEl)) return;
  processElementAttrs(rootEl, lang);

  const walker = document.createTreeWalker(rootEl, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
  let node: Node | null = walker.nextNode();
  while (node) {
    if (node.nodeType === Node.TEXT_NODE) {
      processTextNode(node as Text, lang);
    } else if (node instanceof Element) {
      processElementAttrs(node, lang);
    }
    node = walker.nextNode();
  }
}

export function applyDomTranslations() {
  if (typeof document === "undefined" || !document.body) return;
  document.documentElement.lang = i18nState.lang;
  applyingDom = true;
  try {
    walkSubtree(document.body, i18nState.lang);
  } finally {
    applyingDom = false;
  }
}

export function setLang(pref: LangPref) {
  const normalized: LangPref = VALID_PREFS.has(pref) ? pref : "auto";
  if (typeof localStorage !== "undefined") {
    localStorage.setItem(STORAGE_KEY, normalized);
  }
  i18nState.pref = normalized;
  i18nState.lang = resolveLang(normalized);
  applyDomTranslations();
}

export function installI18n() {
  if (typeof document === "undefined") return;
  document.documentElement.lang = i18nState.lang;
  applyDomTranslations();

  if (observerInstalled) return;
  observerInstalled = true;

  const observer = new MutationObserver((mutations) => {
    if (applyingDom) return;
    const lang = i18nState.lang;
    applyingDom = true;
    try {
      for (const m of mutations) {
        if (m.type === "characterData" && m.target.nodeType === Node.TEXT_NODE) {
          processTextNode(m.target as Text, lang);
        } else if (m.type === "attributes" && m.target instanceof Element) {
          processElementAttrs(m.target, lang);
        } else if (m.type === "childList") {
          for (const added of m.addedNodes) {
            walkSubtree(added, lang);
          }
        }
      }
    } finally {
      applyingDom = false;
    }
  });

  observer.observe(document.body, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
    attributeFilter: [...TRANSLATABLE_ATTRS],
  });

  // 系統語言變更時（如瀏覽器/系統切換）若為 auto 則自動跟隨
  window.addEventListener("languagechange", () => {
    if (i18nState.pref === "auto") {
      i18nState.lang = detectSystemLang();
      applyDomTranslations();
    }
  });
}
