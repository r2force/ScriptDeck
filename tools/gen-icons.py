#!/usr/bin/env python3
"""Convert lucide SVG icons to a C# file with WPF StreamGeometry path strings."""
import re, sys, os, html

SRC = os.environ.get("LUCIDE_ICONS_DIR", "/tmp/lucide/package/icons")
OUT = os.environ.get("ICON_OUT", os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "src/Desktop/Controls/IconGeometries.cs"))

ICONS = [
    # palette / keys
    "folder-open", "globe", "terminal", "brush-cleaning", "hard-drive-download",
    "wifi", "monitor-cog", "volume-2", "lock-keyhole", "refresh-cw", "power",
    "database", "cloud-upload", "camera", "code-2", "gamepad-2", "music", "sun",
    # nav
    "layout-grid", "clock-3", "scroll-text", "server", "book-open", "settings",
    # ui
    "chevron-down", "pencil", "plus", "trash-2", "x", "download", "arrow-right",
    "check-circle-2", "play", "menu", "grid-2x2", "activity", "clock", "upload",
    "shield-check", "circle-check", "calendar", "file-text", "triangle-alert",
    "image", "circle-x", "timer", "user", "folder", "ban", "package",
]

TOKEN = re.compile(r'([MmLlHhVvCcSsQqTtAaZz])|([-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?)')
ARGS = {"M":2,"m":2,"L":2,"l":2,"H":1,"h":1,"V":1,"v":1,"C":6,"c":6,"S":4,"s":4,
        "Q":4,"q":4,"T":2,"t":2,"A":7,"a":7,"Z":0,"z":0}

def fmt(n: float) -> str:
    s = f"{n:.4f}".rstrip("0").rstrip(".")
    if s in ("-0", "", "-"):
        s = "0"
    return s

def tokenize(d: str):
    pos = 0
    while pos < len(d):
        m = TOKEN.match(d, pos)
        if not m:
            if d[pos].isspace() or d[pos] == ",":
                pos += 1
                continue
            raise ValueError(f"bad char {d[pos]!r} in path at {pos}: {d[:80]!r}")
        pos = m.end()
        if m.group(1):
            yield ("cmd", m.group(1))
        else:
            yield ("num", float(m.group(2)))

def normalize_path(d: str) -> str:
    """Expand implicit command repetitions; re-emit explicit absolute/relative commands."""
    out = []
    toks = list(tokenize(d))
    i = 0
    cur_cmd = None
    while i < len(toks):
        kind, val = toks[i]
        if kind == "cmd":
            cur_cmd = val
            i += 1
            if cur_cmd in ("Z", "z"):
                out.append(cur_cmd)
                continue
        if cur_cmd is None:
            raise ValueError("path data must start with a moveto")
        n = ARGS[cur_cmd]
        nums = []
        while i < len(toks) and toks[i][0] == "num":
            nums.append(toks[i][1])
            i += 1
            if len(nums) == n:
                # emit this repetition
                out.append(cur_cmd + " ".join(fmt(x) for x in nums))
                nums = []
                # implicit repetition: M becomes L, others repeat
                if i < len(toks) and toks[i][0] == "num":
                    if cur_cmd in ("M", "m"):
                        cur_cmd = "L" if cur_cmd == "M" else "l"
                    continue
                break
        if nums:
            raise ValueError(f"wrong arg count for {cur_cmd}: leftover {nums}")
    return " ".join(out)

def num(el, name, default=0.0):
    v = el.get(name)
    return float(v) if v is not None else default

def parse_attrs(tag: str) -> dict:
    return dict(re.findall(r'([a-zA-Z-]+)\s*=\s*"([^"]*)"', tag))

def elements(svg: str):
    # match simple self-closing or paired tags of interest
    for m in re.finditer(r'<(path|circle|line|polyline|polygon|rect|ellipse)\b([^>]*?)(/>|>(.*?)</\1>)', svg, re.S):
        tag, attrs = m.group(1), parse_attrs(m.group(2))
        yield tag, attrs

def points_to_path(pts: str, close: bool) -> str:
    nums = [float(x) for x in re.split(r'[\s,]+', pts.strip()) if x]
    if len(nums) % 2:
        raise ValueError("odd point count")
    parts = []
    for idx in range(0, len(nums), 2):
        cmd = "M" if idx == 0 else "L"
        parts.append(f"{cmd}{fmt(nums[idx])} {fmt(nums[idx+1])}")
    if close:
        parts.append("Z")
    return " ".join(parts)

def svg_to_wpfd(attrs: dict) -> str:
    pass

def element_to_path(tag: str, a: dict) -> str:
    if tag == "path":
        return normalize_path(a["d"])
    if tag == "circle":
        cx, cy, r = num(a,"cx"), num(a,"cy"), num(a,"r")
        return (f"M{fmt(cx-r)} {fmt(cy)} A{fmt(r)} {fmt(r)} 0 1 0 {fmt(cx+r)} {fmt(cy)} "
                f"A{fmt(r)} {fmt(r)} 0 1 0 {fmt(cx-r)} {fmt(cy)} Z")
    if tag == "ellipse":
        cx, cy, rx, ry = num(a,"cx"), num(a,"cy"), num(a,"rx"), num(a,"ry")
        return (f"M{fmt(cx-rx)} {fmt(cy)} A{fmt(rx)} {fmt(ry)} 0 1 0 {fmt(cx+rx)} {fmt(cy)} "
                f"A{fmt(rx)} {fmt(ry)} 0 1 0 {fmt(cx-rx)} {fmt(cy)} Z")
    if tag == "line":
        return f"M{fmt(num(a,'x1'))} {fmt(num(a,'y1'))} L{fmt(num(a,'x2'))} {fmt(num(a,'y2'))}"
    if tag == "polyline":
        return points_to_path(a["points"], close=False)
    if tag == "polygon":
        return points_to_path(a["points"], close=True)
    if tag == "rect":
        x, y = num(a,"x"), num(a,"y")
        w, h = num(a,"width"), num(a,"height")
        rx = num(a,"rx"); ry = num(a,"ry") or rx
        if rx <= 0:
            return f"M{fmt(x)} {fmt(y)} H{fmt(x+w)} V{fmt(y+h)} H{fmt(x)} Z"
        rx = min(rx, w/2); ry = min(ry, h/2)
        return (f"M{fmt(x+rx)} {fmt(y)} H{fmt(x+w-rx)} A{fmt(rx)} {fmt(ry)} 0 0 1 {fmt(x+w)} {fmt(y+ry)} "
                f"V{fmt(y+h-ry)} A{fmt(rx)} {fmt(ry)} 0 0 1 {fmt(x+w-rx)} {fmt(y+h)} "
                f"H{fmt(x+rx)} A{fmt(rx)} {fmt(ry)} 0 0 1 {fmt(x)} {fmt(y+h-ry)} "
                f"V{fmt(y+ry)} A{fmt(rx)} {fmt(ry)} 0 0 1 {fmt(x+rx)} {fmt(y)} Z")
    raise ValueError(f"unsupported element {tag}")

def pascal(name: str) -> str:
    return "".join(p.capitalize() for p in re.split(r'[-_]', name))

def main():
    missing = [n for n in ICONS if not os.path.exists(f"{SRC}/{n}.svg")]
    if missing:
        print("MISSING:", missing, file=sys.stderr)
        sys.exit(1)
    entries = []
    for name in ICONS:
        svg = open(f"{SRC}/{name}.svg", encoding="utf-8").read()
        sub = svg[svg.find("<svg"):]
        subs = []
        for tag, attrs in elements(sub):
            try:
                subs.append(element_to_path(tag, attrs))
            except Exception as e:
                print(f"{name}: {tag}: {e}", file=sys.stderr)
                sys.exit(1)
        if not subs:
            print(f"{name}: no geometry", file=sys.stderr)
            sys.exit(1)
        combined = " ".join(subs)
        entries.append((pascal(name), combined))

    lines = []
    lines.append("// <auto-generated>")
    lines.append("// Generated from lucide-static v1.94.0 SVG icons (ISC License, https://lucide.dev).")
    lines.append("// Do not edit by hand: regenerate with tools/gen-icons (see harness/recipes.md).")
    lines.append("// </auto-generated>")
    lines.append("namespace ScriptDeck.Desktop.Controls;")
    lines.append("")
    lines.append("/// <summary>Lucide icon identifiers used by the panel.</summary>")
    lines.append("public enum LucideIcon")
    lines.append("{")
    for i, (n, _) in enumerate(entries):
        comma = "," if i < len(entries) - 1 else ""
        lines.append(f"    {n}{comma}")
    lines.append("}")
    lines.append("")
    lines.append("/// <summary>SVG path data (24x24 viewBox) for each icon, in WPF StreamGeometry syntax.</summary>")
    lines.append("public static class IconGeometries")
    lines.append("{")
    lines.append("    public static readonly IReadOnlyDictionary<LucideIcon, string> PathData =")
    lines.append("        new Dictionary<LucideIcon, string>")
    lines.append("        {")
    for n, d in entries:
        lines.append(f'            [LucideIcon.{n}] = "{d}",')
    lines.append("        };")
    lines.append("}")
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    open(OUT, "w", encoding="utf-8", newline="\n").write("\n".join(lines) + "\n")
    print(f"wrote {OUT}: {len(entries)} icons, {os.path.getsize(OUT)} bytes")

if __name__ == "__main__":
    main()
