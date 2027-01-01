import json
from pathlib import Path
import re
import subprocess

SCRIPT_DIR = Path(__file__).resolve().parent
with open(SCRIPT_DIR / "avr_fuses.json", "r", encoding="utf-8") as f:
  db = json.load(f)

by_name = {k.lower(): k for k in db}
by_sig = {
    v["signature"].lower(): k for k, v in db.items() if v.get("signature")
}

# Run avrdude -p ? without raising on non-zero exit code
res = subprocess.run(
    ["avrdude", "-p", "?"],
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
    text=True,
    check=False,
)
out = res.stdout

parts = re.findall(r"^\s*([a-zA-Z0-9_-]+)\s*=\s*(.+?)\s*$", out, re.MULTILINE)

matched, unmatched = [], []
for part_id, desc in parts:
  key = desc.strip().lower()
  if key in by_name:
    matched.append((part_id, desc, by_name[key], "name"))
  else:
    unmatched.append((part_id, desc))

print(f"Total AVRDUDE 8.3 parts: {len(parts)}")
print(f"Matched by name: {len(matched)}")
print(f"Needs signature/alias match ({len(unmatched)}):")
for pid, desc in unmatched:
  print(f"  {pid:18} -> {desc}")
