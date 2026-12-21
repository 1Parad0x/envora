"""Turn two real, piped Envora transcripts into standalone SVGs."""
from html import escape
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / "target" / "release" / ("envora.exe" if os.name == "nt" else "envora")


def capture(folder, args, name, title):
    environment = os.environ.copy()
    for key in ["ORBIT_DATABASE_URL", "VIRTUAL_ENV"]:
        environment.pop(key, None)
    result = subprocess.run([EXE, *args], cwd=ROOT / "examples" / folder,
                            env=environment, capture_output=True, encoding="utf-8", timeout=15)
    if result.returncode != 1 or result.stderr:
        raise RuntimeError("The demo needs an incompatible Node.js version and an unmodified fixture.")
    lines = result.stdout.splitlines()
    prompt = "$ " + " ".join(["envora", *args])
    rows = []
    top = 40
    colors = {"✗": "#ff9095", "✓": "#70ddb3", "!": "#f8c679", "i": "#a7b8cc",
              "−": "#ff9b9b", "+": "#80e0b0"}
    for index, line in enumerate([prompt, "", *lines]):
        if not line:
            top += 11
            continue
        if not line.isprintable():
            raise ValueError("Unexpected control sequence")
        text = line.strip()
        color = colors.get(text.split()[0], "#dbe6f5")
        if text.isupper() and len(text) <= 22:
            color = "#ff9095" if text == "BLOCKER" else "#76d5fa"
        if index == 0:
            color = "#acf0c9"
        rows.append(f'<text x="25" y="{top}" fill="{color}">{escape(line)}</text>')
        top += 23
    width = max(len(prompt), max(map(len, lines))) * 10 + 64
    height = top + 8
    svg = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img">',
        f'<title>{escape(title)}</title>',
        '<rect width="100%" height="100%" rx="14" fill="#111923"/>',
        '<g font-family="DejaVu Sans Mono,Consolas,monospace" font-size="16" xml:space="preserve">',
        *rows, "</g>", "</svg>",
    ]
    destination = ROOT / "docs" / "assets" / f"{name}.svg"
    destination.write_text("\n".join(svg) + "\n", encoding="utf-8")


if __name__ == "__main__":
    capture("orbit", [], "demo", "Envora checking the Orbit example")
    capture("comparison", ["diff", "working.json", "broken.json"], "environment-diff",
            "A comparison between two synthetic environments")
