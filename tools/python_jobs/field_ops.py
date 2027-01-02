"""Calibrate a sampled field and measure the connected region inside a polygon."""

import json
from pathlib import Path

import numpy as np
from scipy.linalg import solve
from shapely import contains_xy, from_wkb
from skimage.measure import label, regionprops


def measure():
    field = np.load("field.npy", allow_pickle=False)
    with np.load("calibration.npz", allow_pickle=False) as calibration:
        gain, bias = solve(calibration["matrix"], np.loadtxt("targets.csv", delimiter=","))
    scale = json.loads(Path("settings.json").read_text(encoding="utf-8"))["scale"]
    polygon = from_wkb(Path("boundary.wkb").read_bytes())
    y, x = np.indices(field.shape)
    inside = contains_xy(polygon, x, y)
    image = np.where(inside, scale * (field * gain + bias), 0.0)
    region, = regionprops(label(inside), intensity_image=image)
    return image, {"pixels": int(region.area), "mean": float(region.intensity_mean)}
