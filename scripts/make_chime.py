"""Generate the small, muted-but-clear chime used when voice mode becomes ready.

Requirements from the last review: quieter than before, a little duller/low-end
weight, yet still clean and crisp on the attack. So: lower pitch, short soft
attack, brief body, muted low partial, and a quiet high sparkle for clarity.
"""
from pathlib import Path
import wave

import numpy as np

ROOT = Path(__file__).resolve().parents[1]
RATE = 16_000
DURATION = 0.55
PEAK = 0.34


def voice(freq: float, start: float, gain: float, decay: float, partials) -> np.ndarray:
    t = np.arange(int(RATE * DURATION)) / RATE
    x = np.maximum(t - start, 0.0)
    active = t >= start
    attack = np.where(active, 1.0 - np.exp(-x / 0.006), 0.0)
    body = np.where(active, np.exp(-x / decay), 0.0)
    tone = np.zeros_like(t)
    for ratio, level in partials:
        tone += level * np.sin(2 * np.pi * freq * ratio * x)
    return gain * attack * body * tone


def main() -> None:
    # A4-ish root for weight, G5 for clarity: feels dull-warm, still articulate.
    signal = voice(
        440.0,
        0.0,
        0.85,
        0.20,
        [(1.0, 1.00), (2.0, 0.18), (3.0, 0.06)],
    ) + voice(
        784.0,
        0.055,
        0.42,
        0.13,
        [(1.0, 1.00), (2.0, 0.12)],
    )

    fade = np.ones_like(signal)
    tail = int(RATE * 0.12)
    fade[-tail:] = np.linspace(1.0, 0.0, tail)
    signal = signal * fade

    peak = np.max(np.abs(signal))
    signal = signal / max(1e-9, peak) * PEAK
    pcm = (signal * 32767).astype("<i2").tobytes()
    for target in (
        ROOT / "models/sounds/chime.wav",
        ROOT / "crates/ui/assets/sounds/chime.wav",
    ):
        target.parent.mkdir(parents=True, exist_ok=True)
        with wave.open(str(target), "wb") as output:
            output.setnchannels(1)
            output.setsampwidth(2)
            output.setframerate(RATE)
            output.writeframes(pcm)
        print(target)


if __name__ == "__main__":
    main()
