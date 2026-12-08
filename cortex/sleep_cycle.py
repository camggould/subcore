"""Nightly 3:00 AM Sleep & Dream Cycle: counterfactual dreams, LoRA dataset, mlx-lm update, GRU replay."""

from __future__ import annotations

import asyncio
import json
import logging
import sys
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Any, Optional

from config import Settings, get_settings
from core.plasticity_gate import PlasticityGate
from core.predictive_model import PredictiveCore
from db import EpisodicDB
from schemas import EpisodicEvent, StateVector, format_utc_iso, utc_now

logger = logging.getLogger(__name__)


class SleepCycleRunner:
    """Orchestrates nightly episodic consolidation, dream synthesis, LoRA training, and GRU replay."""

    def __init__(
        self,
        settings: Settings,
        db: EpisodicDB,
        predictive_core: PredictiveCore,
        plasticity_gate: PlasticityGate,
    ) -> None:
        self.settings = settings
        self.db = db
        self.predictive_core = predictive_core
        self.plasticity_gate = plasticity_gate
        self._last_scheduled_date: Optional[date] = None

    # ------------------------------------------------------------------
    # 1. Dream Counterfactual Generation
    # ------------------------------------------------------------------

    @staticmethod
    def _parse_payload(event: EpisodicEvent) -> dict[str, Any]:
        try:
            parsed = json.loads(event.payload_json)
            return parsed if isinstance(parsed, dict) else {"raw": event.payload_json}
        except json.JSONDecodeError:
            return {"raw": event.payload_json}

    def _build_mock_dreams_markdown(
        self,
        events: list[EpisodicEvent],
        state: StateVector,
        run_ts: datetime,
    ) -> str:
        header = f"\n## Sleep Cycle — {format_utc_iso(run_ts)}\n"
        lines = [
            header,
            f"- **End-of-Day State:** `{state.to_prompt_tag()}`",
            f"- **Episodes Replayed:** {len(events)}",
            "",
        ]
        if not events:
            lines.append(
                "### Quiet Consolidation\n"
                "- **Observation:** No high-surprise anomalies occurred today.\n"
                "- **Counterfactual:** If evening stress had risen above baseline, warm 2700K "
                "ambient lighting and a brief recovery nudge would have preserved sleep readiness.\n"
            )
            return "\n".join(lines) + "\n"

        for idx, ev in enumerate(events, start=1):
            payload = self._parse_payload(ev)
            if ev.event_type == "workout_completed":
                summary = payload.get("summary", "Completed training session")
                lines.append(
                    f"### Dream {idx}: Post-Workout Recovery (`workout_completed`)\n"
                    f"- **Episode:** {summary}\n"
                    f"- **Counterfactual:** Had the session pushed aerobic strain higher while HRV "
                    f"trended down, shifting afternoon lighting warmer and prompting earlier hydration "
                    f"would accelerate parasympathetic rebound.\n"
                )
            elif ev.event_type == "hrv_deviation":
                drop_pct = payload.get("drop_pct", "15+")
                lines.append(
                    f"### Dream {idx}: Autonomic Strain Buffer (`hrv_deviation`)\n"
                    f"- **Episode:** HRV dipped {drop_pct}% below the 7-day rolling mean.\n"
                    f"- **Counterfactual:** Treating this dip as an early fatigue signal—deferring "
                    f"high-intensity work and checking in softly—avoids compounding friction tomorrow.\n"
                )
            elif ev.event_type == "high_surprise":
                lines.append(
                    f"### Dream {idx}: Routine Shift Adaptation (`high_surprise`)\n"
                    f"- **Episode:** Sustained prediction error detected (`{ev.payload_json}`).\n"
                    f"- **Counterfactual:** Asking a concise clarifying question before adapting "
                    f"baseline weights prevents overfitting transient schedule anomalies.\n"
                )
            else:
                note_text = payload.get("text", ev.payload_json)
                lines.append(
                    f"### Dream {idx}: User Context Integration (`user_note`)\n"
                    f"- **Episode:** User noted: \"{note_text}\"\n"
                    f"- **Counterfactual:** Conditioning proactive check-ins on this explicit context "
                    f"keeps companion tone calibrated without noisy interruptions.\n"
                )
        return "\n".join(lines) + "\n"

    def _generate_dreams_with_mlx(
        self,
        events: list[EpisodicEvent],
        state: StateVector,
        run_ts: datetime,
    ) -> str:
        """Lazily load `mlx-lm` Teacher model to synthesize counterfactual dream scenarios."""
        try:
            from mlx_lm import generate, load  # Lazy import: optional on non-macOS / MOCK_MLX=true
        except ImportError as exc:
            logger.warning(
                "mlx-lm is not installed (%s); falling back to deterministic dream synthesis.",
                exc,
            )
            return self._build_mock_dreams_markdown(events, state, run_ts)

        try:
            model, tokenizer = load(self.settings.teacher_model_id)
            serialized_events = "\n".join(
                f"- [{ev.event_type}] ({format_utc_iso(ev.timestamp)}): {ev.payload_json}"
                for ev in events
            ) or "- No major anomalies recorded."
            prompt = (
                "You are the nightly consolidation teacher for a local personal companion.\n"
                f"Current internal state: {state.to_prompt_tag()}\n"
                f"Today's episodic anomalies:\n{serialized_events}\n\n"
                "Write concise Markdown counterfactual scenarios exploring how the companion "
                "should interpret and gently respond to similar situations in the future."
            )
            generated = generate(model, tokenizer, prompt=prompt, max_tokens=450, verbose=False)
            return (
                f"\n## Sleep Cycle — {format_utc_iso(run_ts)}\n"
                f"- **End-of-Day State:** `{state.to_prompt_tag()}`\n\n"
                f"{generated.strip()}\n"
            )
        except Exception as exc:
            logger.warning("MLX Teacher generation failed (%s); falling back to mock dreams.", exc)
            return self._build_mock_dreams_markdown(events, state, run_ts)

    def _append_dreams(self, markdown_entry: str) -> Path:
        dreams_path = self.settings.dreams_path
        dreams_path.parent.mkdir(parents=True, exist_ok=True)
        if not dreams_path.exists():
            dreams_path.write_text("# Subcortical Dream Log\n", encoding="utf-8")
        with dreams_path.open("a", encoding="utf-8") as fh:
            fh.write(markdown_entry)
        return dreams_path

    # ------------------------------------------------------------------
    # 2. LoRA JSONL Dataset Compilation
    # ------------------------------------------------------------------

    def _compile_lora_dataset(
        self, events: list[EpisodicEvent], state: StateVector
    ) -> tuple[Path, Path, int]:
        """Write `train.jsonl` and `valid.jsonl` in mlx-lm chat format with `<state>` prefix."""
        train_dir = self.settings.lora_train_dir
        train_dir.mkdir(parents=True, exist_ok=True)
        train_path = train_dir / "train.jsonl"
        valid_path = train_dir / "valid.jsonl"

        state_tag = state.to_prompt_tag()
        system_prompt = (
            "You are a calm, local-first personal companion calibrated by subcortical state signals."
        )

        samples: list[dict[str, Any]] = []
        for ev in events:
            payload = self._parse_payload(ev)
            if ev.event_type == "workout_completed":
                summary = payload.get("summary", "Workout completed")
                user_msg = f"{state_tag}\nEvent: workout_completed — {summary}. How should we check in?"
                assistant_msg = (
                    "Nice work finishing that session. Keep fluids and electrolytes handy, and let's "
                    "ease evening lighting warmer if recovery feels heavy later."
                )
            elif ev.event_type == "hrv_deviation":
                drop_pct = payload.get("drop_pct", "15")
                user_msg = f"{state_tag}\nEvent: hrv_deviation (-{drop_pct}% vs 7d mean). Suggest a nudge."
                assistant_msg = (
                    "Your HRV dipped noticeably below baseline today. Consider pacing intense work, "
                    "taking short breaks, and prioritizing an earlier wind-down tonight."
                )
            elif ev.event_type == "high_surprise":
                user_msg = f"{state_tag}\nEvent: high_surprise routine shift detected. Respond calmly."
                assistant_msg = (
                    "Today's rhythm looks quite different from usual. Let me know with /note if you're "
                    "traveling or switching schedules so I can keep baselines steady."
                )
            else:
                note_text = payload.get("text", ev.payload_json)
                user_msg = f"{state_tag}\nUser note logged: {note_text}"
                assistant_msg = (
                    "Got it—I've logged that context and will factor it into check-ins and recovery "
                    "expectations without over-adapting."
                )

            samples.append(
                {
                    "messages": [
                        {"role": "system", "content": system_prompt},
                        {"role": "user", "content": user_msg},
                        {"role": "assistant", "content": assistant_msg},
                    ]
                }
            )

        # Ensure both train.jsonl and valid.jsonl always contain at least one valid chat sample
        baseline_samples = [
            {
                "messages": [
                    {"role": "system", "content": system_prompt},
                    {
                        "role": "user",
                        "content": f"{state_tag}\nGive a brief, grounded status check-in.",
                    },
                    {
                        "role": "assistant",
                        "content": (
                            f"Systems steady—familiarity is {state.familiarity:.2f}, energy "
                            f"{state.energy:.2f}, and surprise {state.surprise:.2f}."
                        ),
                    },
                ]
            },
            {
                "messages": [
                    {"role": "system", "content": system_prompt},
                    {
                        "role": "user",
                        "content": f"{state_tag}\nHow should ambient lighting adapt for evening wind-down?",
                    },
                    {
                        "role": "assistant",
                        "content": (
                            "Dimming WiZ bulbs toward 2700K and ~40% brightness supports a smooth "
                            "transition toward sleep."
                        ),
                    },
                ]
            },
        ]
        while len(samples) < 2:
            samples.append(baseline_samples[len(samples)])

        split_idx = max(1, int(len(samples) * 0.8))
        if split_idx >= len(samples):
            split_idx = len(samples) - 1
        train_rows = samples[:split_idx]
        valid_rows = samples[split_idx:]

        with train_path.open("w", encoding="utf-8") as fh:
            for row in train_rows:
                fh.write(json.dumps(row) + "\n")

        with valid_path.open("w", encoding="utf-8") as fh:
            for row in valid_rows:
                fh.write(json.dumps(row) + "\n")

        return train_path, valid_path, len(samples)

    # ------------------------------------------------------------------
    # 3. MLX LoRA Update (Lazy / Mockable)
    # ------------------------------------------------------------------

    async def _run_lora_update(self, plasticity_locked: bool) -> dict[str, Any]:
        adapter_dir = self.settings.lora_adapter_dir
        adapter_dir.mkdir(parents=True, exist_ok=True)

        if plasticity_locked:
            logger.info("Skipping LoRA adapter update because plasticity is locked.")
            return {"status": "skipped_plasticity_locked", "adapter_dir": str(adapter_dir)}

        if self.settings.mock_mlx:
            meta_path = adapter_dir / "adapter_config.json"
            meta = {
                "mock": True,
                "companion_model_id": self.settings.companion_model_id,
                "updated_at": format_utc_iso(utc_now()),
                "rank": 8,
            }
            meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
            return {
                "status": "mock_updated",
                "adapter_dir": str(adapter_dir),
                "metadata_file": str(meta_path),
            }

        cmd = [
            sys.executable,
            "-m",
            "mlx_lm.lora",
            "--model",
            self.settings.companion_model_id,
            "--train",
            "--data",
            str(self.settings.lora_train_dir),
            "--adapter-path",
            str(adapter_dir),
            "--iters",
            "50",
        ]
        try:
            proc = await asyncio.create_subprocess_exec(
                *cmd,
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.PIPE,
            )
            stdout, stderr = await proc.communicate()
            if proc.returncode != 0:
                err_msg = stderr.decode("utf-8", errors="replace").strip()
                logger.warning("mlx_lm.lora exited with code %d: %s", proc.returncode, err_msg)
                return {
                    "status": "failed",
                    "returncode": proc.returncode,
                    "error": err_msg[:500],
                    "adapter_dir": str(adapter_dir),
                }
            return {
                "status": "updated",
                "adapter_dir": str(adapter_dir),
                "stdout_tail": stdout.decode("utf-8", errors="replace")[-300:],
            }
        except Exception as exc:
            logger.warning("Failed to launch mlx_lm.lora subprocess: %s", exc)
            return {"status": "error", "error": str(exc), "adapter_dir": str(adapter_dir)}

    # ------------------------------------------------------------------
    # Orchestration & Scheduler
    # ------------------------------------------------------------------

    async def run_sleep_cycle(self) -> dict[str, Any]:
        """Execute the full 5-step Sleep & Dream Cycle."""
        run_ts = utc_now()
        unprocessed = await self.db.get_unprocessed_events()
        latest_state = await self.db.get_latest_state()
        plasticity_locked = await self.plasticity_gate.is_locked(self.db)

        if latest_state is None:
            latest_state = StateVector(
                timestamp=run_ts,
                familiarity=0.75,
                energy=0.75,
                surprise=0.25,
                friction=0.25,
                plasticity_locked=plasticity_locked,
            )
        else:
            latest_state = latest_state.model_copy(update={"plasticity_locked": plasticity_locked})

        # Step 1-2: Generate & append counterfactual dreams
        if self.settings.mock_mlx:
            dreams_md = self._build_mock_dreams_markdown(unprocessed, latest_state, run_ts)
        else:
            dreams_md = await asyncio.to_thread(
                self._generate_dreams_with_mlx, unprocessed, latest_state, run_ts
            )
        dreams_path = self._append_dreams(dreams_md)

        # Step 3: Compile train.jsonl & valid.jsonl
        train_path, valid_path, sample_count = self._compile_lora_dataset(unprocessed, latest_state)

        # Step 4: Run LoRA update + GRU nightly replay (70% today + 30% historical)
        cutoff = run_ts - timedelta(hours=24)
        today_ticks = await self.db.get_telemetry_ticks_since(cutoff)
        historical_ticks = await self.db.get_historical_telemetry_ticks(cutoff, limit=500)
        gru_replay = self.predictive_core.nightly_replay_step(
            today_ticks=today_ticks,
            historical_ticks=historical_ticks,
            plasticity_locked=plasticity_locked,
        )
        lora_result = await self._run_lora_update(plasticity_locked=plasticity_locked)

        # Step 5: Mark events processed
        event_ids = [ev.id for ev in unprocessed if ev.id is not None]
        marked_count = await self.db.mark_events_processed(event_ids)

        summary = {
            "timestamp": format_utc_iso(run_ts),
            "events_processed": marked_count,
            "dreams_path": str(dreams_path),
            "train_jsonl": str(train_path),
            "valid_jsonl": str(valid_path),
            "lora_samples": sample_count,
            "lora_result": lora_result,
            "gru_replay": gru_replay,
            "plasticity_locked": plasticity_locked,
        }
        logger.info("Completed sleep cycle: %s", summary)
        return summary

    async def scheduler_loop(
        self, stop_event: asyncio.Event, check_interval_sec: float = 60.0
    ) -> None:
        """Background loop triggering `run_sleep_cycle()` once daily at `SLEEP_CYCLE_HOUR`."""
        while not stop_event.is_set():
            now_local = datetime.now().astimezone()
            if (
                now_local.hour == self.settings.sleep_cycle_hour
                and self._last_scheduled_date != now_local.date()
            ):
                self._last_scheduled_date = now_local.date()
                try:
                    await self.run_sleep_cycle()
                except Exception as exc:
                    logger.warning("Scheduled sleep cycle failed: %s", exc)
            try:
                await asyncio.wait_for(stop_event.wait(), timeout=check_interval_sec)
            except asyncio.TimeoutError:
                continue


async def _run_cli() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    settings = get_settings()
    async with EpisodicDB(settings.db_path) as db:
        core = PredictiveCore(weights_path=settings.gru_weights_path, ema_alpha=settings.ema_alpha)
        gate = PlasticityGate()
        runner = SleepCycleRunner(settings, db, core, gate)
        result = await runner.run_sleep_cycle()
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    asyncio.run(_run_cli())
