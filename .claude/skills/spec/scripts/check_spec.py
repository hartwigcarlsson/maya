#!/usr/bin/env python3
"""Kontrollerar en spec i docs/specs och, om den anges, dess beslutssida.

    python3 check_spec.py docs/specs/002-inloggning.html
    python3 check_spec.py docs/specs/002-inloggning.html --decisions docs/specs/002-beslut.html

Fel ger felkod 1. Varningar ska läsas men stoppar inget.
"""

import argparse
import re
import sys
from pathlib import Path

SECTIONS = [
    "omfattning", "arkitektur", "teknik", "krav", "struktur",
    "konfiguration", "acceptans", "beslut", "risker", "framat",
]

EXTERNAL = [
    (r"<link\b", "<link>"),
    (r"<script\b[^>]*\bsrc\s*=", "<script src>"),
    (r"<iframe\b", "<iframe>"),
    (r"@import\b", "@import"),
    (r"url\(\s*['\"]?(?:https?:)?//", "url() till annan server"),
    (r"\bsrc\s*=\s*['\"](?:https?:)?//", "src till annan server"),
]

errors = []
warnings = []


def error(msg):
    errors.append(msg)


def warn(msg):
    warnings.append(msg)


def find_tokens(start):
    for parent in [start.resolve().parent, *start.resolve().parents]:
        candidate = parent / "docs" / "design-system" / "tokens.css"
        if candidate.is_file():
            return candidate
    return None


def css_vars(text):
    return {m.group(1): " ".join(m.group(2).split()).lower()
            for m in re.finditer(r"(--[\w-]+)\s*:\s*([^;]+);", text)}


def check_standalone(name, html):
    for pattern, label in EXTERNAL:
        if re.search(pattern, html, re.I):
            error(f"{name}: filen är inte fristående, den innehåller {label}.")
    if 'lang="sv"' not in html:
        error(f'{name}: <html lang="sv"> saknas.')


def check_tokens(name, html, tokens_path):
    if tokens_path is None:
        warn(f"{name}: hittade inte docs/design-system/tokens.css, färger och mått är inte jämförda.")
        return
    source = css_vars(tokens_path.read_text(encoding="utf-8"))
    style = re.search(r"<style>(.*?)</style>", html, re.S)
    for var, value in css_vars(style.group(1) if style else "").items():
        if var in source and source[var] != value:
            error(f"{name}: {var} är {value} men tokens.css säger {source[var]}. Kopiera värdet på nytt.")


def text_of(fragment):
    return re.sub(r"<[^>]+>", " ", fragment)


def check_spec(path, html):
    name = path.name

    if not re.fullmatch(r"\d{3}-[a-z0-9]+(?:-[a-z0-9]+)*\.html", name):
        error(f"{name}: filnamnet ska ha formen NNN-kort-namn.html, med gemener, siffror och bindestreck.")

    left = sorted(set(re.findall(r"\[\[[^\]]*\]\]", html)))
    if left:
        error(f"{name}: {len(left)} platshållare från mallen är kvar, till exempel {left[0]}.")

    # Avsnitten, i ordning och med rätt nummer.
    found = re.findall(r'<section id="([^"]+)">\s*<h2><span class="num">(\d+)</span>', html)
    if [f[0] for f in found] != SECTIONS:
        error(f"{name}: avsnitten ska vara {', '.join(SECTIONS)} i den ordningen. Hittade {', '.join(f[0] for f in found) or 'inga'}.")
    elif [int(f[1]) for f in found] != list(range(1, len(SECTIONS) + 1)):
        error(f"{name}: avsnitten är inte numrerade 1 till {len(SECTIONS)}.")

    # Länkar inom sidan.
    ids = set(re.findall(r'\bid="([^"]+)"', html))
    for target in sorted(set(re.findall(r'href="#([^"]+)"', html))):
        if target not in ids:
            error(f'{name}: länken #{target} pekar på ett id som inte finns.')

    def section(sid):
        m = re.search(rf'<section id="{sid}">(.*?)</section>', html, re.S)
        return m.group(1) if m else ""

    defined = set()

    # Krav.
    req = re.findall(r'<td class="id">([^<]+)</td>', section("krav"))
    for r in req:
        if not re.fullmatch(r"[A-Z]\d+", r):
            error(f"{name}: kravnumret {r} ska vara en bokstav följd av en siffra.")
    for r in sorted(set(req)):
        if req.count(r) > 1:
            error(f"{name}: kravnumret {r} förekommer {req.count(r)} gånger.")
    if not req:
        error(f"{name}: avsnittet Krav har inga numrerade krav.")
    if not any(r.startswith("Q") for r in req):
        warn(f"{name}: inga krav under Kvalitet (Q).")
    defined.update(req)

    # Acceptanstest.
    steps = re.findall(r'<td class="id">([^<]+)</td>', section("acceptans"))
    if steps != [str(i) for i in range(1, len(steps) + 1)] or not steps:
        error(f"{name}: acceptanstestets punkter ska vara numrerade 1, 2, 3 ... Hittade {', '.join(steps) or 'inga'}.")

    # Beslut.
    beslut = section("beslut")
    anchors = re.findall(r'<div class="decision" id="(b\d+)">\s*<span class="id">(B\d+)</span>', beslut)
    # Ordningen får avvika: fattade och öppna beslut kan stå under var sin underrubrik.
    anchors.sort(key=lambda a: int(a[0][1:]))
    numbers = [int(a[0][1:]) for a in anchors]
    if numbers != list(range(1, len(numbers) + 1)):
        error(f"{name}: besluten ska vara numrerade B1, B2, B3 ... Hittade {', '.join(a[1] for a in anchors) or 'inga'}.")
    for anchor, label in anchors:
        if anchor.upper() != label:
            error(f'{name}: beslutet med id="{anchor}" är märkt {label}.')
    if not anchors and "Inga beslut" not in text_of(beslut):
        error(f'{name}: avsnittet Beslut har inga beslut. Finns det inga, skriv "Inga beslut att ta i det här steget."')
    defined.update(a[1] for a in anchors)

    # Risker.
    risks = re.findall(r'<td class="id">(R\d+)</td>', section("risker"))
    if risks != [f"R{i}" for i in range(1, len(risks) + 1)]:
        error(f"{name}: riskerna ska vara numrerade R1, R2, R3 ...")
    defined.update(risks)

    # Hänvisningar i löptexten.
    body = re.sub(r"<style>.*?</style>", "", html, flags=re.S)
    body = re.sub(r"<(pre|code)\b.*?</\1>", " ", body, flags=re.S)
    prefixes = {d[0] for d in defined}
    for ref in sorted(set(re.findall(r"\b([A-Z]\d{1,2})\b", text_of(body)))):
        if ref[0] in prefixes and ref not in defined:
            warn(f"{name}: texten nämner {ref}, som inte finns som krav, beslut eller risk.")

    return [a[1] for a in anchors]


def check_decisions(path, html, spec_path, spec_decisions):
    name = path.name
    expected = spec_path.name[:3] + "-beslut.html"
    if name != expected:
        error(f"{name}: beslutssidan ska heta {expected}.")
    if path.resolve().parent != spec_path.resolve().parent:
        error(f"{name}: beslutssidan ska ligga i samma katalog som specen, annars fungerar inte länkarna.")

    file_value = re.search(r"\bfile:\s*'([^']*)'", html)
    if not file_value or file_value.group(1) != spec_path.name:
        error(f"{name}: SPEC.file ska vara '{spec_path.name}'. Är exemplet från mallen kvar?")
    number = re.search(r"\bnumber:\s*'([^']*)'", html)
    if not number or number.group(1) != spec_path.name[:3]:
        error(f"{name}: SPEC.number ska vara '{spec_path.name[:3]}'.")

    data = re.search(r"var DECISIONS = \[(.*?)\n  \];", html, re.S)
    page_ids = re.findall(r"\bid:\s*'(B\d+)'", data.group(1) if data else "")
    if page_ids != spec_decisions:
        error(f"{name}: besluten på sidan ({', '.join(page_ids) or 'inga'}) ska vara desamma som i specen ({', '.join(spec_decisions) or 'inga'}), i nummerordning.")
    if data:
        alternatives = len(re.findall(r"\blabel:", data.group(1))) - len(page_ids)
        effects = len(re.findall(r"\beffect:", data.group(1)))
        if effects != alternatives:
            error(f"{name}: {alternatives} alternativ men {effects} rader med effect. Varje alternativ ska ha en, och förslagen ingen.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("spec", type=Path)
    parser.add_argument("--decisions", type=Path, help="beslutssidan, NNN-beslut.html")
    parser.add_argument("--tokens", type=Path, help="tokens.css, om den inte hittas av sig själv")
    args = parser.parse_args()

    tokens = args.tokens or find_tokens(args.spec)

    spec_html = args.spec.read_text(encoding="utf-8")
    check_standalone(args.spec.name, spec_html)
    check_tokens(args.spec.name, spec_html, tokens)
    spec_decisions = check_spec(args.spec, spec_html)

    if args.decisions:
        page_html = args.decisions.read_text(encoding="utf-8")
        check_standalone(args.decisions.name, page_html)
        check_tokens(args.decisions.name, page_html, tokens)
        check_decisions(args.decisions, page_html, args.spec, spec_decisions)

    for w in warnings:
        print("VARNING  " + w)
    for e in errors:
        print("FEL      " + e)
    if errors:
        print(f"\n{len(errors)} fel, {len(warnings)} varningar.")
        return 1
    print(f"Inga fel, {len(warnings)} varningar.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
