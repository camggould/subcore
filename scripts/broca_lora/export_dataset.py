#!/usr/bin/env python3
"""Export Mote's clean, authentic conversational turns from SQLite into an mlx-lm
LoRA training dataset (`train.jsonl` / `valid.jsonl`).

Filters out:
- Action cards, error fallbacks, empty/tiny stubs
- Recent broken Apple 3B test replies (ids >= 1254 on the experimental branch)
- Stiff corporate-drift essay walls (`- **Point:**`, "worth noting", etc.)

Preserves Mote's real voice (sharp, lowercase, unscripted companion) and pairs each
reply with the preceding 2-4 turns of context so the LoRA learns conversational rhythm,
pushback, wit, and everyday room/music/story reactions.
"""

import argparse
from datetime import datetime
import json
import os
import random
import re
import sqlite3
from pathlib import Path

# ZERO hardcoded system/persona prompt — the LoRA learns Mote's voice, identity, and
# rhythm organically from his real lived conversational history (just like neocortical
# consolidation during sleep), matching zero-prompt Latent Broca inference 1:1.

CORP_MARKERS = (
    "worth noting",
    "from an architectural standpoint",
    "key takeaway",
    "in summary,",
    "i'd be happy to",
    "as an ai",
    "antigravity cli is temporarily unavailable",
    "bedroom light’s too sharp",
    "bedroom light's too sharp",
    "holy chaos—",
    "flexing the same wild energy",
    "cameron, i hear you—",
)


def clean_text(text: str) -> str:
    s = (text or "").strip()
    # Strip inline story-reply JSON envelopes from user messages into natural phrasing
    s = re.sub(r"\[\[story_reply:\{[^\n]*?\}\]\]\s*", "(replying to your story) ", s)
    # Strip raw action cards & image markers
    s = re.sub(r"\[\[action_card:\{[^\n]*?\}\]\]", "", s)
    s = re.sub(r"\[\[image:/gallery/[^\]]+\]\]", "[shared an image]", s)
    s = re.sub(r"\[\[bsky_post:\{[^\n]*?\}\]\]", "", s)
    s = re.sub(r"_Studio loop active[\s\S]*?_", "", s)
    s = re.sub(r"\s*<next\s*/>\s*", "\n\n", s)
    return s.strip()


def is_good_mote_reply(
    msg_id: int,
    mode: str | None,
    raw: str,
    max_id: int | None = None,
    skip_range: tuple[int, int] | None = None,
) -> bool:
    if max_id is not None and msg_id > max_id:
        return False
    if skip_range is not None and skip_range[0] <= msg_id <= skip_range[1]:
        return False
    if (mode or "").lower() == "bluesky":
        return False
    if "[[action_card:" in raw or "[[bsky_post:" in raw:
        return False
    cleaned = clean_text(raw)
    if len(cleaned) < 18 or len(cleaned) > 1200:
        return False
    low = cleaned.lower()
    if any(m in low for m in CORP_MARKERS):
        return False
    if low.startswith((
        "paused the studio session",
        "hit the ",
        "no active studio session",
        "replied to @",
        "posted to bluesky",
        "posted on bluesky",
    )):
        return False
    # Skip heavy bold-bullet essay walls or raw code dumps (coding stays on Frontier)
    if "```" in cleaned:
        return False
    bold_bullets = sum(
        1
        for ln in cleaned.splitlines()
        if ln.lstrip().startswith(("- **", "* **", "1. **", "2. **"))
    )
    if bold_bullets >= 2:
        return False
    return True


def parse_iso(ts: str) -> datetime | None:
    try:
        return datetime.fromisoformat(ts.replace("Z", "+00:00"))
    except Exception:
        return None


def export_dataset(
    db_path: Path,
    out_dir: Path,
    max_id: int | None = None,
    skip_range: tuple[int, int] | None = None,
) -> None:
    conn = sqlite3.connect(str(db_path))
    rows = conn.execute(
        "SELECT id, timestamp, role, mode, content FROM chat_messages ORDER BY id ASC"
    ).fetchall()
    conn.close()

    examples = []
    for i, (msg_id, ts_str, role, mode, content) in enumerate(rows):
        if role != "assistant":
            continue
        if not is_good_mote_reply(msg_id, mode, content, max_id, skip_range):
            continue
        a_dt = parse_iso(ts_str or "")

        reply = clean_text(content)
        # Collect up to 4 preceding non-empty turns (ending on a user turn within 3 min so
        # autonomous proactive check-ins aren't mis-paired with unrelated old user prompts!)
        history = []
        last_user_dt = None
        for j in range(max(0, i - 6), i):
            _, h_ts, h_role, h_mode, h_content = rows[j]
            if h_role not in ("user", "assistant"):
                continue
            if (h_mode or "").lower() == "bluesky":
                continue
            if "[[action_card:" in (h_content or "") or "[[bsky_post:" in (h_content or ""):
                continue
            hc = clean_text(h_content)
            if not hc or len(hc) > 700:
                continue
            if h_role == "user":
                last_user_dt = parse_iso(h_ts or "")
            history.append({"role": h_role, "content": hc})

        # Ensure history ends with a recent direct user message (<= 240s gap)
        while history and history[-1]["role"] != "user":
            history.pop()
        if not history:
            continue
        if a_dt and last_user_dt:
            gap = (a_dt - last_user_dt).total_seconds()
            if gap < -5 or gap > 240:
                continue

        # Collapse consecutive same-role messages so chat template stays strictly alternating
        merged = []
        for turn in history[-4:]:
            if merged and merged[-1]["role"] == turn["role"]:
                merged[-1]["content"] += "\n" + turn["content"]
            else:
                merged.append(turn)
        if not merged or merged[-1]["role"] != "user":
            continue
        if merged[0]["role"] == "assistant":
            merged = merged[1:]
        if not merged:
            continue

        messages = merged + [{"role": "assistant", "content": reply}]
        examples.append({"messages": messages})

    random.Random(42).shuffle(examples)
    val_count = max(16, int(len(examples) * 0.10))
    valid = examples[:val_count]
    train = examples[val_count:]

    out_dir.mkdir(parents=True, exist_ok=True)
    for name, subset in (("train.jsonl", train), ("valid.jsonl", valid)):
        p = out_dir / name
        with p.open("w", encoding="utf-8") as f:
            for ex in subset:
                f.write(json.dumps(ex, ensure_ascii=False) + "\n")

    print(
        f"Exported {len(examples)} clean Mote turns -> "
        f"{len(train)} train, {len(valid)} valid in {out_dir}"
    )


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--db", default="data/subcortical.db")
    ap.add_argument("--out", default="data/broca_lora/dataset")
    ap.add_argument(
        "--max-id",
        type=int,
        default=None,
        help="Optional upper bound on chat_messages.id",
    )
    ap.add_argument(
        "--skip-range",
        default="1253:1309",
        help="Optional inclusive id range start:end to exclude broken test turns",
    )
    args = ap.parse_args()
    sr = None
    if args.skip_range and ":" in args.skip_range:
        a, b = args.skip_range.split(":", 1)
        sr = (int(a), int(b))
    export_dataset(Path(args.db), Path(args.out), args.max_id, sr)
