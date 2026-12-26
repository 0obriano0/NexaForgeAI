"""Source-only milestone snapshot. Never invokes a Git write operation."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
from datetime import datetime, timezone, timedelta

root = Path(__file__).resolve().parents[1]
stage, mode = sys.argv[1:]
assert stage in ("1","2","3","4","5","051","060","070","071") and mode in ("list", "save")
def git(*args):
    return subprocess.check_output(["git", "--no-optional-locks", *args], cwd=root).decode("utf8").split("\0")

versions = {
    "051": ("v0.5.1", "0.5.0 223c957"),
    "060": ("v0.6.0", "0.5.1 6490a3e"),
    "071": ("v0.7.1", "0.7.0 725dcab"),
    "070": ("v0.7.0", "0.6.0 04cf54e"),
}
label, start = versions.get(stage, (f"階段 {stage}", "0.4.2"))
if stage in versions:
    target = root / "docs/testing" / label[1:] / "files.md"
else:
    target = root / f"docs/testing/0.5.0/files-{stage}.md"

if mode == "list":
    changes = sorted({s[3:] for s in git("status", "--porcelain", "-uall", "-z") if s} |
                     {target.relative_to(root).as_posix()})
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(f"# {label} 累積提交清單\n\n由使用者親手操作 Git。從 {start} 基準累計，含驗收及交接文件。\n\n" +
                      "".join(f"- `{f}`\n" for f in changes), encoding="utf8")
    print(len(changes))
    sys.exit()
date = datetime.now(timezone(timedelta(hours=8))).date()
base = Path("E:/NexaForgeData/snapshots")
assert base.resolve() == base
out = base / (f"{date}-{label}" if stage in versions else f"{date}-stage{stage}")
out.mkdir(parents=True, exist_ok=not (out / "SHA256.json").exists())
assert out.resolve() == out
manifest = {}
for name in git("ls-files", "-z", "--cached", "--others", "--exclude-standard"):
    if not name or name.startswith(("docs/testing/", "docs/reviews/")):
        continue
    if not re.fullmatch(r"(?:src/|src-tauri/(?:src/|icons/|capabilities/)?|scripts/|tests/|docs/|samples/)?[\w./-]+",name):
        continue
    p = root / name
    if p.suffix.lower() not in {".js",".vue",".ts",".css",".mjs",".md",".rs",".toml",".lock",".json",".py",
                             ".ps1",".cmd",".html",".png",".ico",".cpp",".txt",".csv",".xml",".svg"} and name not in {".gitignore",".npmrc"}:
        continue
    assert p.resolve() == p and p.is_relative_to(root) and p.stat().st_size < 8_000_000
    assert not {"target","node_modules",".git","claude",".cache","models",".env"}.intersection(p.parts)
    dest = out / name
    dest.parent.mkdir(parents=True,exist_ok=True)
    content = p.read_bytes()
    if b"BEGIN " + b"PRIVATE KEY" in content or re.search(rb"(?i)C:[\\/]+Users[\\/]+brian|hf_[a-zA-Z0-9]{30,}",content):
        raise ValueError(name)
    assert dest.resolve() == dest
    if not dest.exists():
        with dest.open("xb") as h:
            h.write(content)
    assert dest.read_bytes() == content
    manifest[name]=hashlib.sha256(content).hexdigest()
assert {"src-tauri/Cargo.lock","package-lock.json","src-tauri/src/lib.rs","Start.cmd"} <= set(manifest)
(out / "SHA256.json").write_text(json.dumps(manifest,indent=2),encoding="utf8")
print(out,len(manifest))
