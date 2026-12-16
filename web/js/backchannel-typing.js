// Native ES module for rendering the inline Backchannel multi-agent typing indicator.

const MAX_OVERLAP_AVATARS = 3;

export function isGenericThinkingLabel(kind, label) {
  if (kind === "tool") return false;
  const norm = String(label || "")
    .trim()
    .toLowerCase()
    .replace(/\.+$/, "")
    .replace(/…+$/, "")
    .trim();
  return !norm || norm === "thinking" || norm === "typing";
}

export function normalizeActiveAgents(activeAgents, participants = []) {
  if (!Array.isArray(activeAgents) || !activeAgents.length) return [];
  const byPartId = new Map();
  if (Array.isArray(participants)) {
    for (const p of participants) {
      if (p && p.id) byPartId.set(p.id, p);
    }
  }
  const seen = new Set();
  const out = [];
  for (const raw of activeAgents) {
    if (!raw || !raw.agent_id || seen.has(raw.agent_id)) continue;
    seen.add(raw.agent_id);
    const part = byPartId.get(raw.agent_id);
    const name = String(part?.name || raw.name || "Agent").trim() || "Agent";
    const accent = String((part && part.accent) || raw.accent || "#38bdf8");
    const avatarUrl = String((part && part.avatar_url) || raw.avatar_url || "");
    const kind = String(raw.kind || "thinking");
    const label = String(raw.label || "").trim() || "Thinking…";
    out.push({
      agentId: String(raw.agent_id),
      name,
      accent,
      avatarUrl,
      kind,
      label,
    });
  }
  return out;
}

function buildNameParts(agents) {
  const n = agents.length;
  if (n === 1) {
    return [{ text: agents[0].name, accent: agents[0].accent, isName: true }];
  }
  if (n === 2) {
    return [
      { text: agents[0].name, accent: agents[0].accent, isName: true },
      { text: " and ", isName: false },
      { text: agents[1].name, accent: agents[1].accent, isName: true },
    ];
  }
  if (n === 3) {
    return [
      { text: agents[0].name, accent: agents[0].accent, isName: true },
      { text: ", ", isName: false },
      { text: agents[1].name, accent: agents[1].accent, isName: true },
      { text: ", and ", isName: false },
      { text: agents[2].name, accent: agents[2].accent, isName: true },
    ];
  }
  const remaining = n - 2;
  return [
    { text: agents[0].name, accent: agents[0].accent, isName: true },
    { text: ", ", isName: false },
    { text: agents[1].name, accent: agents[1].accent, isName: true },
    { text: `, and ${remaining} others`, isName: false },
  ];
}

function buildStatusText(agents) {
  if (agents.length === 1) {
    return agents[0].label || "Thinking…";
  }
  const firstNorm = agents[0].label.trim().toLowerCase();
  const allSameLabel =
    Boolean(firstNorm) &&
    agents.every((a) => a.label.trim().toLowerCase() === firstNorm);
  if (allSameLabel) {
    return agents[0].label;
  }
  const specific = agents.filter((a) => !isGenericThinkingLabel(a.kind, a.label));
  if (!specific.length) {
    return "Thinking…";
  }
  const shown = specific.slice(0, 2).map((a) => `${a.name}: ${a.label}`);
  if (specific.length > 2) {
    shown.push(`+${specific.length - 2} more`);
  }
  return shown.join(" · ");
}

export function buildMultiAgentTypingModel(activeAgents, participants = []) {
  const agents = normalizeActiveAgents(activeAgents, participants);
  if (!agents.length) return null;

  const sig = agents
    .map((a) => `${a.agentId}|${a.name}|${a.accent}|${a.avatarUrl}|${a.kind}|${a.label}`)
    .join(";");

  return {
    mode: agents.length > 1 ? "multi" : "single",
    agents,
    avatars: agents.slice(0, MAX_OVERLAP_AVATARS),
    nameParts: buildNameParts(agents),
    statusText: buildStatusText(agents),
    tooltip: agents.map((a) => `${a.name}: ${a.label}`).join("\n"),
    sig,
  };
}

export function renderBackchannelTypingIndicator(
  stackEl,
  activeAgents,
  participants = [],
  helpers = {}
) {
  if (!stackEl) return;
  const { renderAgentAvatarHtml, isSameDomSig } = helpers;
  const model = buildMultiAgentTypingModel(activeAgents, participants);
  if (!model) {
    if (typeof isSameDomSig === "function") isSameDomSig(stackEl, "");
    stackEl.classList.add("hidden");
    stackEl.innerHTML = "";
    return;
  }

  stackEl.classList.remove("hidden");
  if (typeof isSameDomSig === "function" && isSameDomSig(stackEl, model.sig)) {
    return;
  }

  const row = document.createElement("div");
  row.className = "bc-typing-row";
  row.setAttribute("role", "status");
  row.title = model.tooltip;
  row.dataset.activeCount = String(model.agents.length);
  row.dataset.agentIds = model.agents.map((a) => a.agentId).join(",");

  const avatarsEl = document.createElement("span");
  avatarsEl.className =
    model.avatars.length > 1 ? "bc-typing-avatars is-multi" : "bc-typing-avatars";
  model.avatars.forEach((agent, idx) => {
    const avWrap = document.createElement("span");
    avWrap.className = "bc-typing-avatar";
    avWrap.style.zIndex = String(model.avatars.length - idx);
    if (typeof renderAgentAvatarHtml === "function") {
      avWrap.innerHTML = renderAgentAvatarHtml(
        {
          id: agent.agentId,
          name: agent.name,
          accent: agent.accent,
          avatar_url: agent.avatarUrl,
        },
        "w-4 h-4",
        "text-[9px]",
        ""
      );
    } else {
      const fallback = document.createElement("span");
      fallback.className =
        "w-4 h-4 rounded-full inline-flex items-center justify-center text-[9px] font-semibold text-white shrink-0";
      fallback.style.background = `${agent.accent}33`;
      fallback.textContent = agent.name.charAt(0).toUpperCase() || "A";
      avWrap.appendChild(fallback);
    }
    avatarsEl.appendChild(avWrap);
  });
  row.appendChild(avatarsEl);

  const namesEl = document.createElement("span");
  namesEl.className = "bc-typing-names";
  for (const part of model.nameParts) {
    const span = document.createElement("span");
    if (part.isName) {
      span.className = "font-medium";
      span.style.color = part.accent;
    }
    span.textContent = part.text;
    namesEl.appendChild(span);
  }
  row.appendChild(namesEl);

  const dots = document.createElement("span");
  dots.className = "bc-typing-dots";
  dots.setAttribute("aria-hidden", "true");
  dots.innerHTML =
    '<span class="bc-typing-dot"></span><span class="bc-typing-dot"></span><span class="bc-typing-dot"></span>';
  row.appendChild(dots);

  const labelEl = document.createElement("span");
  labelEl.className = "bc-typing-label";
  labelEl.textContent = model.statusText;
  row.appendChild(labelEl);

  stackEl.innerHTML = "";
  stackEl.appendChild(row);
}
