// Rich inline chat cards for device deploys and generic Studio completions.
export const RICH_CARD_KINDS = new Set([
  "device_deploy",
  "device_deploy_error",
  "studio_complete",
  "studio_halt",
]);

const SANDBOX_DRAWER_EXT_RE = /\.(?:html|svg|png|jpe?g|webp|gif)$/i;
const COOLDOWN_ACTIVE_RE = /cooldown active/i;
const ACTION_RELOAD_SVG = `<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>`;

const CARD_ACTION_SPECS = {
  force_rebuild: {
    defaultLabel: "Rebuild anyway",
    busyLabel: "Starting…",
    doneLabel: "Rebuilding…",
    runningLabel: "Rebuild Running",
    endpoint: "/api/app/local-build/rebuild",
    buildBody: (act) => ({
      force: true,
      bypass_cooldown: true,
      reason: act.reason || "Force rebuild (bypass cooldown)",
    }),
    onStarted: () => {
      if (typeof globalThis.ensureLocalBuildPolling === "function") {
        globalThis.ensureLocalBuildPolling();
      }
      if (typeof globalThis.checkLocalBuildStatus === "function") {
        globalThis.checkLocalBuildStatus(false);
      }
    },
  },
  force_ios_deploy: {
    defaultLabel: "Deploy anyway",
    busyLabel: "Starting…",
    doneLabel: "Deploying iOS…",
    runningLabel: "Deploy Running",
    endpoint: "/api/app/local-build/deploy-ios",
    buildBody: (act) => ({
      force: true,
      bypass_cooldown: true,
      reason: act.reason || "Force iOS deploy (bypass cooldown)",
    }),
    onStarted: () => {
      if (typeof globalThis.window?.dispatchEvent === "function" && typeof CustomEvent === "function") {
        globalThis.window.dispatchEvent(new CustomEvent("subcore:ios-deploy-started"));
      }
    },
  },
};
const LEGACY_OTA_READY_RE =
  /^iOS build `?([0-9a-f]{6,40})`? ready over (?:Tailscale )?OTA\s*[—–-]\s*install here:\s*(https?:\/\/\S+?)[.,;!?]?$/i;
const LEGACY_IOS_LAN_RE =
  /^iOS app updated to `?([0-9a-f]{6,40})`? on your iPhone(?:\s*\(OTA:\s*(https?:\/\/[^)\s]+)\))?\.?$/i;
const LEGACY_IOS_KICKOFF_RE =
  /^\*?\(Building & installing merged `main` iOS `([0-9a-f]{6,40})`[^)]*\)\*?$/i;
const LEGACY_REBUILD_KICKOFF_RE =
  /^\*?\(Pulling merged `main` `([0-9a-f]{6,40})`[^)]*\)\*?$/i;

export function resolveSafeCardUrl(rawUrl, resolveUrlFn = null) {
  const trimmed = typeof rawUrl === "string" ? rawUrl.trim() : "";
  if (!trimmed) return null;
  if (/^https?:\/\//i.test(trimmed)) return trimmed;
  if (trimmed.startsWith("/") && !trimmed.startsWith("//")) {
    return typeof resolveUrlFn === "function" ? resolveUrlFn(trimmed) : trimmed;
  }
  return null;
}

export function inferArtifactLinkLabel(rawUrl) {
  const s = String(rawUrl || "").trim();
  const pr = /\/pull\/(\d+)/.exec(s);
  if (pr) return `PR #${pr[1]}`;
  const issue = /\/issues\/(\d+)/.exec(s);
  if (issue) return `Issue #${issue[1]}`;
  const commit = /\/commit\/([0-9a-f]{7,40})/i.exec(s);
  if (commit) return `Commit ${commit[1].slice(0, 7)}`;
  if (s.startsWith("/sandbox/")) {
    const clean = s.slice(9).split(/[?#]/)[0].replace(/^\/+|\/+$/g, "");
    if (clean.endsWith("/index.html")) {
      const name = clean.slice(0, -11).split("/").filter(Boolean).pop();
      if (name) return name.toLowerCase().includes("preview") ? name : `${name} preview`;
    }
    const segs = clean.split("/").filter(Boolean);
    if (segs.length >= 2) return `${segs[segs.length - 2]}/${segs[segs.length - 1]}`;
    if (segs.length === 1) return segs[0];
  }
  if (s.startsWith("/gallery/")) {
    const fname = s.slice(9).split(/[?#]/)[0].replace(/^\/+|\/+$/g, "");
    if (fname) return fname;
  }
  return /^https?:\/\/([^/?#]+)/i.exec(s)?.[1]?.replace(/^www\./i, "") || "Open";
}

export function normalizeActionLinks(rawLinks, fallbackUrl = null, resolveUrlFn = null) {
  const out = [];
  const seen = new Set();
  const push = (rawUrl, rawLabel, primary) => {
    const href = resolveSafeCardUrl(rawUrl, resolveUrlFn);
    if (!href || seen.has(href) || out.length >= 4) return;
    seen.add(href);
    const url = String(rawUrl || "").trim();
    const label = typeof rawLabel === "string" && rawLabel.trim() ? rawLabel.trim() : inferArtifactLinkLabel(url);
    out.push({
      label, url, href,
      primary: Boolean(primary),
      isSandboxPreview: url.startsWith("/sandbox/") && SANDBOX_DRAWER_EXT_RE.test(url.split(/[?#]/)[0]),
    });
  };
  if (Array.isArray(rawLinks)) {
    for (const item of rawLinks) if (item && typeof item === "object") push(item.url, item.label, item.primary);
  }
  if (out.length === 0 && fallbackUrl) push(fallbackUrl, "", true);
  let seenPrimary = false;
  for (const link of out) {
    if (link.primary) { if (seenPrimary) link.primary = false; seenPrimary = true; }
  }
  return out;
}

export function normalizeActionDetails(rawDetails) {
  const list = Array.isArray(rawDetails)
    ? rawDetails
    : typeof rawDetails === "string" && rawDetails.trim() ? rawDetails.split(/\r?\n/) : [];
  const out = [];
  for (const item of list) {
    if (typeof item !== "string") continue;
    const trimmed = item.trim();
    if (trimmed) out.push(trimmed);
    if (out.length >= 8) break;
  }
  return out;
}

export function normalizeCardActions(rawActions) {
  if (!Array.isArray(rawActions)) return [];
  const out = [];
  const seen = new Set();
  for (const item of rawActions) {
    if (!item || typeof item !== "object") continue;
    const id = typeof item.id === "string" ? item.id.trim() : "";
    if (!id || !Object.prototype.hasOwnProperty.call(CARD_ACTION_SPECS, id) || seen.has(id)) continue;
    seen.add(id);
    const spec = CARD_ACTION_SPECS[id];
    const label = typeof item.label === "string" && item.label.trim() ? item.label.trim().slice(0, 48) : spec.defaultLabel;
    const reason = typeof item.reason === "string" && item.reason.trim() ? item.reason.trim().slice(0, 160) : null;
    out.push({
      id,
      label,
      primary: Boolean(item.primary),
      ...(reason ? { reason } : {}),
    });
    if (out.length >= 2) break;
  }
  return out;
}

export function resolveCardActions(action) {
  const explicit = normalizeCardActions(action?.actions);
  if (explicit.length > 0) return explicit;
  if (action?.kind !== "device_deploy_error") return [];
  const combined = [action.subtitle, ...normalizeActionDetails(action.details)].filter(Boolean).join("\n");
  if (!COOLDOWN_ACTIVE_RE.test(combined)) return [];
  const isIos = /\biOS\b/i.test(String(action.title || "")) || /iOS deploy cooldown active/i.test(combined);
  return [
    isIos
      ? { id: "force_ios_deploy", label: "Deploy anyway", primary: true }
      : { id: "force_rebuild", label: "Rebuild anyway", primary: true },
  ];
}

export function extractLegacyDeployCards(text) {
  const src = String(text || "");
  if (!/(?:iOS build|iOS app updated|merged `main`)/i.test(src)) return { cleaned: src, actions: [] };
  const kept = [];
  const actions = [];
  for (const line of src.split(/\r?\n/)) {
    const trimmed = line.trim();
    let m;
    if ((m = LEGACY_OTA_READY_RE.exec(trimmed))) {
      const [, sha, url] = m;
      actions.push({
        kind: "device_deploy", title: "iOS Update Ready",
        subtitle: `Build ${sha} ready over Tailscale OTA`, url,
        links: [{ label: "Install Update", url, primary: true }],
        details: [`Build ${sha}`, "Published over Tailscale OTA"],
      });
    } else if ((m = LEGACY_IOS_LAN_RE.exec(trimmed))) {
      const [, sha, otaUrl] = m;
      actions.push({
        kind: "device_deploy", title: "iOS App Updated",
        subtitle: `Installed build ${sha} on device`, url: otaUrl || null,
        ...(otaUrl ? { links: [{ label: "OTA Release", url: otaUrl }] } : {}),
        details: [`Build ${sha}`, "Installed wirelessly on device"],
      });
    } else if ((m = LEGACY_IOS_KICKOFF_RE.exec(trimmed))) {
      actions.push({
        kind: "device_deploy", title: "Deploying iOS App",
        subtitle: `Building ${m[1]} for paired device`, url: null,
        details: [`Target build ${m[1]}`],
      });
    } else if ((m = LEGACY_REBUILD_KICKOFF_RE.exec(trimmed))) {
      actions.push({
        kind: "device_deploy", title: "Rebuilding App",
        subtitle: `Pulling ${m[1]}, testing & relaunching`, url: null,
        details: [`Target build ${m[1]}`],
      });
    } else {
      kept.push(line);
    }
  }
  return actions.length ? { cleaned: kept.join("\n").replace(/\n{3,}/g, "\n\n").trim(), actions } : { cleaned: src, actions: [] };
}

export function isRichCardAction(action) {
  if (!action || typeof action !== "object") return false;
  if (RICH_CARD_KINDS.has(action.kind || "")) return true;
  return (Array.isArray(action.links) && action.links.length > 0) ||
    (Array.isArray(action.actions) && action.actions.length > 0) ||
    (Array.isArray(action.details) && action.details.length > 0) ||
    (typeof action.details === "string" && action.details.trim().length > 0);
}

const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
};

export function createRichActionCard(action, style, opts = {}) {
  const ownerAgentId = opts.ownerAgentId || null;
  const resolveUrlFn = typeof opts.resolveUrl === "function" ? opts.resolveUrl
    : typeof globalThis.resolveHubAssetUrl === "function" ? (u) => globalThis.resolveHubAssetUrl(u, ownerAgentId) : null;
  const openDrawerFn = typeof opts.openSandboxDrawer === "function" ? opts.openSandboxDrawer
    : typeof globalThis.openSandboxDrawer === "function" ? globalThis.openSandboxDrawer : null;
  const fetchFn = typeof opts.fetch === "function" ? opts.fetch
    : typeof globalThis.fetch === "function" ? globalThis.fetch.bind(globalThis) : null;
  const links = normalizeActionLinks(action.links, action.url, resolveUrlFn);
  const cardActions = resolveCardActions(action);
  const details = normalizeActionDetails(action.details);

  const card = el("div", "rich-chat-card");
  card.dataset.cardKind = action.kind || "action";
  card.style.setProperty("--rc-accent", style.accent);
  card.style.setProperty("--rc-bg", style.bg);
  card.style.setProperty("--rc-border", style.border);

  const header = el("div", "rich-chat-card-header");
  const iconEl = el("span", "rich-chat-card-icon");
  iconEl.innerHTML = style.svg;
  const textWrap = el("div", "rich-chat-card-text");
  textWrap.appendChild(el("div", "rich-chat-card-title", action.title));
  if (action.subtitle) textWrap.appendChild(el("div", "rich-chat-card-sub", String(action.subtitle).replaceAll(" · ", " — ")));
  header.appendChild(iconEl);
  header.appendChild(textWrap);

  let detailsPanel = null;
  if (details.length > 0) {
    const toggleBtn = el("button", "rich-chat-card-toggle");
    toggleBtn.type = "button";
    toggleBtn.setAttribute("aria-expanded", "false");
    toggleBtn.setAttribute("aria-label", "Toggle details");
    toggleBtn.innerHTML = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>`;
    detailsPanel = el("div", "rich-chat-card-details");
    detailsPanel.hidden = true;
    const listEl = el("ul", "rich-chat-card-detail-list");
    for (const line of details) listEl.appendChild(el("li", "", line));
    detailsPanel.appendChild(listEl);
    toggleBtn.addEventListener("click", () => {
      const next = toggleBtn.getAttribute("aria-expanded") !== "true";
      toggleBtn.setAttribute("aria-expanded", next ? "true" : "false");
      detailsPanel.hidden = !next;
      card.classList.toggle("is-expanded", next);
    });
    header.appendChild(toggleBtn);
  }
  card.appendChild(header);

  let actionStatusEl = null;
  const setActionStatus = (msg, isError = false) => {
    if (!msg) {
      if (actionStatusEl) {
        actionStatusEl.hidden = true;
        actionStatusEl.textContent = "";
      }
      return;
    }
    if (!actionStatusEl) {
      actionStatusEl = el("div", "rich-chat-card-action-status");
      if (detailsPanel && typeof card.insertBefore === "function") {
        card.insertBefore(actionStatusEl, detailsPanel);
      } else {
        card.appendChild(actionStatusEl);
      }
    }
    actionStatusEl.classList.toggle("is-error", isError);
    actionStatusEl.hidden = false;
    actionStatusEl.textContent = msg;
  };

  if (links.length > 0 || cardActions.length > 0) {
    const linksRow = el("div", "rich-chat-card-links");
    for (const link of links) {
      const a = el("a", `rich-chat-card-link${link.primary ? " is-primary" : ""}`);
      a.href = link.href;
      if (link.isSandboxPreview && openDrawerFn) {
        a.addEventListener("click", (ev) => {
          if (ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey) return;
          ev.preventDefault();
          openDrawerFn(link.url, ownerAgentId);
        });
      } else {
        a.target = "_blank";
        a.rel = "noopener noreferrer";
      }
      a.appendChild(el("span", "rich-chat-card-link-label", link.label));
      a.appendChild(el("span", "rich-chat-card-link-ext", "↗"));
      linksRow.appendChild(a);
    }
    for (const act of cardActions) {
      const spec = CARD_ACTION_SPECS[act.id];
      if (!spec) continue;
      const btn = el("button", `rich-chat-card-action${act.primary ? " is-primary" : ""}`);
      btn.type = "button";
      btn.dataset.cardAction = act.id;
      const actIcon = el("span", "rich-chat-card-action-icon");
      actIcon.innerHTML = ACTION_RELOAD_SVG;
      const actLabel = el("span", "rich-chat-card-link-label", act.label);
      btn.appendChild(actIcon);
      btn.appendChild(actLabel);
      let inFlight = false;
      btn.addEventListener("click", async () => {
        if (inFlight || btn.disabled) return;
        if (!fetchFn) {
          setActionStatus("Unavailable in this view.", true);
          return;
        }
        inFlight = true;
        btn.disabled = true;
        btn.setAttribute("aria-busy", "true");
        actLabel.textContent = spec.busyLabel;
        setActionStatus("");
        try {
          const url = resolveUrlFn ? resolveUrlFn(spec.endpoint) : spec.endpoint;
          const res = await fetchFn(url, {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(spec.buildBody(act)),
          });
          if (!res.ok) {
            const errText = (await res.text()).trim();
            throw new Error(errText || `HTTP ${res.status}`);
          }
          let data = null;
          try { data = await res.json(); } catch (_) {}
          btn.classList.toggle("is-done", true);
          actLabel.textContent = data?.already_running ? spec.runningLabel : spec.doneLabel;
          if (typeof opts.onCardActionStarted === "function") {
            opts.onCardActionStarted(act.id, data);
          } else {
            spec.onStarted(data);
          }
        } catch (err) {
          btn.disabled = false;
          actLabel.textContent = act.label;
          const rawMsg = String(err?.message || err || "Action failed").replace(/\s+/g, " ").trim();
          setActionStatus(rawMsg.length > 140 ? `${rawMsg.slice(0, 139)}…` : rawMsg, true);
        } finally {
          inFlight = false;
          if (typeof btn.removeAttribute === "function") btn.removeAttribute("aria-busy");
          else btn.setAttribute("aria-busy", "false");
        }
      });
      linksRow.appendChild(btn);
    }
    card.appendChild(linksRow);
  }
  if (detailsPanel) card.appendChild(detailsPanel);
  return card;
}
