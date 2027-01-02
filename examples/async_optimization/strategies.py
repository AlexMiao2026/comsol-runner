"""Three independent searches for the lowest peak temperature."""

import math
import random


def best(history):
    return min(history, key=lambda row: row["value"])


def compass(history):
    """Try four axis directions about the best point, then halve the step."""
    if not history:
        return 0.5, 0.5
    center = best(history)
    cycle, direction = divmod(len(history) - 1, 4)
    dx, dy = ((-1, 0), (0, 1), (1, 0), (0, -1))[direction]
    step = 0.25 * 0.5 ** cycle
    return bounded(center["x"] + dx * step, center["y"] + dy * step)


def bounded(x, y):
    return max(0, min(x, 1)), max(0, min(y, 1))


def anneal(history):
    """Replay Metropolis decisions from the measured temperatures."""
    if not history:
        return 0.7, 0.3
    current = history[0]
    for i, trial in enumerate(history[1:], 1):
        change = trial["value"] - current["value"]
        if change <= 0 or random.Random(i).random() < math.exp(-change * (100 + 20 * i)):
            current = trial
    rng = random.Random(f"step-{len(history)}")
    radius = 0.35 / math.sqrt(len(history))
    return bounded(rng.gauss(current["x"], radius), rng.gauss(current["y"], radius))


def optimistic(history):
    """Sample the lowest cone envelope using an assumed slope of 0.1."""
    if not history:
        return 0.2, 0.8
    rng = random.Random(f"global-{len(history)}")

    def estimate(point):
        x, y = point
        return max(row["value"] - 0.1 * math.hypot(x - row["x"], y - row["y"])
                   for row in history)

    return min(((rng.random(), rng.random()) for _ in range(128)), key=estimate)


STRATEGIES = {"compass": compass, "anneal": anneal, "optimistic": optimistic}
