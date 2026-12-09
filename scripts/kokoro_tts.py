#!/usr/bin/env python3
"""100% Local Kokoro-82M Neural TTS Helper & Warm Local Daemon for Subcore.

Runs entirely on local Apple Silicon via kokoro-onnx (Apache 2.0, zero cloud billing).
Supports:
  1. Warm persistent HTTP mode: python3 scripts/kokoro_tts.py --serve 8089
     POST http://127.0.0.1:8089/synthesize  {"text": "...", "voice": "am_michael", "speed": 1.02}
     -> returns raw 24kHz WAV bytes in ~150-350ms with zero cold-start penalty.
  2. One-shot CLI mode: python3 scripts/kokoro_tts.py --text "..." --voice am_michael --speed 1.0 --out /tmp/out.wav
"""

import argparse
import io
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import soundfile as sf
from kokoro_onnx import Kokoro

DEFAULT_MODEL = "./data/tts-models/kokoro-v1.0.onnx"
DEFAULT_VOICES = "./data/tts-models/voices-v1.0.bin"
DEFAULT_VOICE = "am_michael"


def load_kokoro(model_path: str, voices_path: str) -> Kokoro:
    if not os.path.isfile(model_path) or not os.path.isfile(voices_path):
        raise FileNotFoundError(f"Kokoro model files not found at {model_path} / {voices_path}")
    return Kokoro(model_path, voices_path)


def synthesize_wav_bytes(kokoro: Kokoro, text: str, voice: str, speed: float, lang: str = "en-us") -> bytes:
    samples, sample_rate = kokoro.create(text, voice=voice, speed=speed, lang=lang)
    buf = io.BytesIO()
    sf.write(buf, samples, sample_rate, format="WAV", subtype="PCM_16")
    return buf.getvalue()


def run_server(port: int, model_path: str, voices_path: str) -> None:
    kokoro = load_kokoro(model_path, voices_path)
    print(f"[kokoro_tts] Warm Kokoro-82M daemon ready on http://127.0.0.1:{port}", flush=True)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format, *args):
            pass

        def do_GET(self):
            if self.path == "/health":
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"status":"ok","engine":"kokoro-82m"}')
            else:
                self.send_response(404)
                self.end_headers()

        def do_POST(self):
            if self.path != "/synthesize":
                self.send_response(404)
                self.end_headers()
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length)
                payload = json.loads(raw.decode("utf-8"))
                text = str(payload.get("text", "")).strip()
                voice = str(payload.get("voice", DEFAULT_VOICE)).strip() or DEFAULT_VOICE
                speed = float(payload.get("speed", 1.0))
                speed = max(0.75, min(1.35, speed))
                lang = "en-gb" if voice.startswith(("bf_", "bm_")) else "en-us"
                if not text:
                    self.send_response(400)
                    self.end_headers()
                    self.wfile.write(b"Empty text")
                    return
                wav_bytes = synthesize_wav_bytes(kokoro, text, voice, speed, lang)
                self.send_response(200)
                self.send_header("Content-Type", "audio/wav")
                self.send_header("Content-Length", str(len(wav_bytes)))
                self.end_headers()
                self.wfile.write(wav_bytes)
            except Exception as exc:
                msg = str(exc).encode("utf-8", errors="replace")
                self.send_response(500)
                self.send_header("Content-Type", "text/plain")
                self.end_headers()
                self.wfile.write(msg)

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.serve_forever()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--serve", type=int, default=0, help="Run persistent local HTTP daemon on port")
    parser.add_argument("--model", default=DEFAULT_MODEL)
    parser.add_argument("--voices", default=DEFAULT_VOICES)
    parser.add_argument("--text", default="")
    parser.add_argument("--voice", default=DEFAULT_VOICE)
    parser.add_argument("--speed", type=float, default=1.0)
    parser.add_argument("--out", default="")
    args = parser.parse_args()

    if args.serve > 0:
        run_server(args.serve, args.model, args.voices)
        return

    kokoro = load_kokoro(args.model, args.voices)
    lang = "en-gb" if args.voice.startswith(("bf_", "bm_")) else "en-us"
    wav = synthesize_wav_bytes(kokoro, args.text, args.voice, args.speed, lang)
    if args.out:
        with open(args.out, "wb") as f:
            f.write(wav)
    else:
        sys.stdout.buffer.write(wav)


if __name__ == "__main__":
    main()
