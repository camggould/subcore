// Sandbox & workspace file link detection, normalization, and auto-linking.
const SANDBOX_PREVIEW_EXT_RE = /\.(?:html|svg)$/i;
const SANDBOX_IMAGE_EXT_RE = /\.(?:png|jpe?g|webp|gif)$/i;
const LOCAL_FILE_EXT_RE =
  /\.(?:md|markdown|txt|json|jsonl|rs|toml|html|css|js|mjs|cjs|jsx|ts|tsx|py|rb|go|java|swift|c|cc|cpp|h|hpp|sh|zsh|yml|yaml|sql|csv|log|pdf|png|jpe?g|webp|gif|svg|xml|glsl|wgsl|vert|frag|wav)$/i;
const EXTERNAL_SCHEME_RE = /^(?:https?|mailto|music|vscode|cursor|obsidian|tel):/i;
const VIRTUAL_PREFIXES = ["/sandbox/", "/workspace/", "./data/sandbox/", "data/sandbox/", "./sandbox/", "sandbox/"];
const BARE_PATH_RE =
  /(^|[\s(→\[])((?:subcore-file:\/\/[^\s<>)\]]+|file:\/\/\/[^\s<>)\]]+|\/(?:sandbox|workspace)\/[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:\/Users\/|~\/)[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:\.\/)?(?:data\/sandbox|sandbox)\/[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?|(?:\.\/)?(?:data|web|src-tauri|ios)\/[A-Za-z0-9._\-\/]+\.(?:md|markdown|txt|json|jsonl|rs|toml|html|css|js|mjs|cjs|jsx|ts|tsx|py|rb|go|java|swift|sh|zsh|yml|yaml|sql|csv|log|pdf|png|jpe?g|webp|gif|svg|xml)(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?))/g;

function stripHrefDecorations(href) {
  return String(href || "")
    .replace(/^(?:subcore-file|file):\/\//i, "")
    .split("#")[0]
    .split("?")[0]
    .replace(/:\d+(?::\d+)?$/, "");
}

export function normalizeVirtualSandboxPath(rawHref) {
  const s = String(rawHref || "").trim().replace(/^subcore-file:\/\//i, "");
  const hashIdx = s.indexOf("#");
  const base = (hashIdx >= 0 ? s.slice(0, hashIdx) : s).split("?")[0];
  const hash = hashIdx >= 0 ? s.slice(hashIdx) : "";
  for (const p of VIRTUAL_PREFIXES) {
    if (base.startsWith(p)) {
      const rel = base.slice(p.length);
      if (!rel || !/^[A-Za-z0-9._\-\/]+$/.test(rel) || rel.includes("..")) return null;
      return `/sandbox/${rel}${hash}`;
    }
  }
  return null;
}

export function normalizeSandboxPreviewHref(href) {
  const norm = href ? normalizeVirtualSandboxPath(href) : null;
  return norm && SANDBOX_PREVIEW_EXT_RE.test(norm.split("#")[0]) ? norm : null;
}
export function isSandboxPreviewHref(href) { return Boolean(normalizeSandboxPreviewHref(href)); }

export function normalizeSandboxImageHref(href) {
  const norm = href ? normalizeVirtualSandboxPath(href) : null;
  return norm && SANDBOX_IMAGE_EXT_RE.test(norm.split("#")[0]) ? norm : null;
}
export function isSandboxImageHref(href) { return Boolean(normalizeSandboxImageHref(href)); }

export function isLocalFileHref(href) {
  if (!href || isSandboxPreviewHref(href) || isSandboxImageHref(href)) return false;
  if (href.startsWith("/gallery/") || href.startsWith("/api/")) return false;
  if (href.startsWith("subcore-file://") || href.startsWith("file://")) return true;
  if (EXTERNAL_SCHEME_RE.test(href)) return false;
  if (href === "/sandbox" || href === "/workspace" || href.startsWith("/sandbox/") || href.startsWith("/workspace/")) return true;
  if (/^(?:\/Users\/|~\/|\.\/|\/Applications\/|\/tmp\/|(?:data|sandbox|web|src-tauri|ios)\/)/.test(href)) return true;
  return LOCAL_FILE_EXT_RE.test(stripHrefDecorations(href));
}

export function cleanLocalFileHref(href) {
  return String(href || "").replace(/^(?:subcore-file|file):\/\//i, "").trim();
}

export function displayLabelForPath(rawPath) {
  const s = String(rawPath || "").trim();
  if (/^file:\/\//i.test(s)) {
    const base = stripHrefDecorations(s).split("/").filter(Boolean).pop() || s;
    try { return decodeURIComponent(base); } catch { return base; }
  }
  if (/^subcore-file:\/\//i.test(s)) return displayLabelForPath(s.replace(/^subcore-file:\/\//i, ""));
  if (s.startsWith("/sandbox/")) return s.slice(9) || "sandbox";
  if (s.startsWith("/workspace/")) return s.slice(11) || "workspace";
  return s;
}

export function targetHrefForPath(rawPath) {
  const s = String(rawPath || "").trim();
  return normalizeSandboxPreviewHref(s) || normalizeSandboxImageHref(s) || (/^(?:file|subcore-file):\/\//i.test(s) ? s : `subcore-file://${s}`);
}

function trimTrailingPunctuation(token) {
  let core = token, trail = "";
  while (core.length > 1) {
    const ch = core[core.length - 1];
    if (".,;!?:".includes(ch)) { trail = ch + trail; core = core.slice(0, -1); continue; }
    if (ch === ")" && (core.match(/\(/g) || []).length < (core.match(/\)/g) || []).length) { trail = ch + trail; core = core.slice(0, -1); continue; }
    if (ch === "]" && (core.match(/\[/g) || []).length < (core.match(/\]/g) || []).length) { trail = ch + trail; core = core.slice(0, -1); continue; }
    break;
  }
  return { core, trail };
}

function looksLikeLinkableInlinePath(raw) {
  const s = String(raw || "").trim();
  if (!s || /[\s<>"'`]/.test(s) || EXTERNAL_SCHEME_RE.test(s) || s.includes("..")) return false;
  if (/^(?:file:\/\/\/|subcore-file:\/\/)\S+$/i.test(s)) return true;
  if (/^(?:\/(?:sandbox|workspace)\/|\/Users\/|~\/|(?:\.\/)?(?:data\/sandbox|sandbox)\/)[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?$/.test(s)) return true;
  return /^(?:\.\/)?(?:data|web|src-tauri|ios)\/[A-Za-z0-9._\-\/]+(?::\d+(?::\d+)?)?(?:#[A-Za-z0-9._\-]+)?$/.test(s)
    && LOCAL_FILE_EXT_RE.test(stripHrefDecorations(s));
}

function autoLinkPlainSegment(segment) {
  return segment.replace(BARE_PATH_RE, (full, prefix, rawToken) => {
    const { core, trail } = trimTrailingPunctuation(rawToken);
    if (!core || core.includes("..") || core === "/sandbox/" || core === "/workspace/") return full;
    return `${prefix}[${displayLabelForPath(core)}](${targetHrefForPath(core)})${trail}`;
  });
}

function normalizeExistingMarkdownLink(token) {
  if (token.startsWith("![")) return token;
  const match = token.match(/^\[([^\]\n]*)\]\(([^)\n]+)\)$/);
  if (!match) return token;
  const [, label, rawTarget] = match;
  const target = rawTarget.trim();
  if (!target || EXTERNAL_SCHEME_RE.test(target) || target.startsWith("/gallery/") || target.startsWith("/api/") || target.startsWith("#")) return token;
  return (isSandboxPreviewHref(target) || isSandboxImageHref(target) || isLocalFileHref(target))
    ? `[${label}](${targetHrefForPath(target)})`
    : token;
}

export function autoLinkWorkspacePaths(mdText) {
  const stripped = String(mdText || "").replace(
    /<sandbox_(?:create|write|run|exec)[\s\S]*$/i,
    "\n\n_(Sandbox snippet was truncated before closing)_"
  );
  return stripped
    .split(/(```[\s\S]*?```|~~~[\s\S]*?~~~)/g)
    .map((part, idx) => {
      if (idx % 2 === 1) return part;
      return part
        .split(/(!?\[[^\]\n]*\]\([^)\n]+\)|`[^`\n]+`|<[^>]+>)/g)
        .map((tok, tIdx) => {
          if (tIdx % 2 === 0) return autoLinkPlainSegment(tok);
          if (tok.startsWith("<")) return tok;
          if (tok.startsWith("`") && tok.endsWith("`")) {
            const inner = tok.slice(1, -1).trim();
            return looksLikeLinkableInlinePath(inner) ? `[${displayLabelForPath(inner)}](${targetHrefForPath(inner)})` : tok;
          }
          return normalizeExistingMarkdownLink(tok);
        })
        .join("");
    })
    .join("");
}

export function linkifyPlainTextSandboxPaths(plainText, escapeHtmlFn) {
  const esc = typeof escapeHtmlFn === "function" ? escapeHtmlFn : (s) => String(s ?? "");
  const src = String(plainText || "");
  if (!src) return "";
  return src
    .split(/(`[^`\n]+`)/g)
    .map((part, idx) => {
      if (idx % 2 === 1) {
        const inner = part.slice(1, -1).trim();
        return looksLikeLinkableInlinePath(inner)
          ? `<a href="${esc(targetHrefForPath(inner))}" class="file-chip">${esc(displayLabelForPath(inner))}</a>`
          : esc(part);
      }
      let out = "", lastIdx = 0, m;
      BARE_PATH_RE.lastIndex = 0;
      while ((m = BARE_PATH_RE.exec(part)) !== null) {
        const [full, prefix, rawToken] = m;
        const { core, trail } = trimTrailingPunctuation(rawToken);
        if (!core || core.includes("..") || core === "/sandbox/" || core === "/workspace/") continue;
        out += esc(part.slice(lastIdx, m.index)) + esc(prefix);
        out += `<a href="${esc(targetHrefForPath(core))}" class="file-chip">${esc(displayLabelForPath(core))}</a>${esc(trail)}`;
        lastIdx = m.index + full.length;
      }
      return out + esc(part.slice(lastIdx));
    })
    .join("");
}

if (typeof window !== "undefined") {
  window.SubcoreSandboxLinks = {
    normalizeVirtualSandboxPath, normalizeSandboxPreviewHref, isSandboxPreviewHref,
    normalizeSandboxImageHref, isSandboxImageHref, isLocalFileHref, cleanLocalFileHref,
    displayLabelForPath, targetHrefForPath, autoLinkWorkspacePaths, linkifyPlainTextSandboxPaths,
  };
}
