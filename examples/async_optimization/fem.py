"""Steady heat conduction in a unit square with a movable conductive patch."""

import json
import math
import os
from pathlib import Path


def assemble(x, y, n):
    """Assemble the interior P1 equations with zero temperature on all edges."""
    size = (n - 1) ** 2
    matrix = [dict() for _ in range(size)]
    load = [0.0] * size

    def node(i, j):
        if 0 < i < n and 0 < j < n:
            return (j - 1) * (n - 1) + i - 1
        return None

    def triangle(i, j, step):
        # The two legs meet at (i, j). The other two basis gradients are
        # perpendicular, so only the legs contribute to the stiffness.
        corner = node(i, j)
        ends = node(i + step, j), node(i, j + step)
        cx, cy = (i + step / 3) / n, (j + step / 3) / n
        conductivity = 1 + 3 * math.exp(-45 * ((cx - x) ** 2 + (cy - y) ** 2))
        source = 1 + 6 * math.exp(-50 * ((cx - 0.35) ** 2 + (cy - 0.65) ** 2))
        for index in (corner, *ends):
            if index is not None:
                load[index] += source / (6 * n * n)
        for end in ends:
            for row, col in ((corner, end), (end, corner)):
                if row is not None:
                    entries = matrix[row]
                    entries[row] = entries.get(row, 0.0) + conductivity / 2
                    if col is not None:
                        entries[col] = entries.get(col, 0.0) - conductivity / 2

    for j in range(n):
        for i in range(n):
            triangle(i, j, 1)
            triangle(i + 1, j + 1, -1)
    return matrix, load


def dot(a, b):
    return sum(u * v for u, v in zip(a, b))


def solve(x, y, n=20):
    """Return peak nodal temperature and the infinity norm of the residual."""
    if not (0 <= x <= 1 and 0 <= y <= 1 and 2 <= n <= 128):
        raise ValueError("Use x and y in [0, 1] and 2 to 128 cells per side.")
    matrix, load = assemble(x, y, n)

    def multiply(vector):
        return [sum(a * vector[i] for i, a in row.items()) for row in matrix]

    # Conjugate gradients with a diagonal preconditioner.
    diagonal = [row[i] for i, row in enumerate(matrix)]
    temperature = [0.0] * len(load)
    residual = load.copy()
    direction = [r / d for r, d in zip(residual, diagonal)]
    product = dot(residual, direction)
    for _ in range(8 * n):
        image = multiply(direction)
        alpha = product / dot(direction, image)
        temperature = [t + alpha * p for t, p in zip(temperature, direction)]
        residual = [r - alpha * v for r, v in zip(residual, image)]
        if max(map(abs, residual)) <= 1e-11:
            error = max(abs(b - v) for b, v in zip(load, multiply(temperature)))
            if error > 1e-10:
                raise ArithmeticError(f"Residual too large: {error}")
            return dict(x=x, y=y, n=n, value=max(temperature), residual=error)
        scaled = [r / d for r, d in zip(residual, diagonal)]
        updated = dot(residual, scaled)
        beta = updated / product
        direction = [z + beta * p for z, p in zip(scaled, direction)]
        product = updated
    raise ArithmeticError("Conjugate gradients did not converge.")


if __name__ == "__main__":
    params = json.loads(os.environ["COMSOLQ_PARAMS"])
    print("COMSOLQ_PROGRESS 5 Assembling the mesh", flush=True)
    result = solve(float(params["x"]), float(params["y"]), int(params.get("n", 20)))
    print("COMSOLQ_PROGRESS 95 Saving the temperature", flush=True)
    result["seed_id"] = params["seed_id"]
    Path("result.json").write_text(json.dumps(result, allow_nan=False), encoding="utf-8")
