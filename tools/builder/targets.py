"""Export the native adapter's build targets for Builder discovery."""

import json
from pathlib import Path
import re


ROOT = Path(__file__).resolve().parent
OUTPUT = ROOT / "config/targets.json"


def native_targets():
    project = (ROOT / "src/project.rs").read_text(encoding="utf-8")
    main = (ROOT / "src/main.rs").read_text(encoding="utf-8")
    tiers = re.search(r"const TIERS:.*?=\s*\[([^]]+)\];", project, re.S)
    installer = re.search(r'op == "build" && target == "([a-z0-9_-]+)" => rt.total\(\|\| build::installer', main)
    if not tiers or not installer or "parse_tier_selection(selection)?" not in main:
        raise ValueError("Review the native build dispatch before exporting targets.")
    ids = [name.lower() for name in re.findall(r"BuildTier::(\w+)", tiers[1])]
    if not ids or len(ids) != len(tiers[1].rstrip(", ").split(",")):
        raise ValueError("Expected named build tiers.")
    return {"version": 1, "targets": [
        {"id": name, "platforms": ["macos", "windows"]} for name in [*ids, installer[1]]
    ]}


if __name__ == "__main__":
    data = native_targets()
    OUTPUT.parent.mkdir(exist_ok=True)
    OUTPUT.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
