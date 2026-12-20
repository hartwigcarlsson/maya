#!/usr/bin/env python3
"""Uppdaterar datablocket "state" i en plan medan den byggs. Öppna sidor visar ändringen inom ett par sekunder.

    update_plan.py PLAN phase building --now "Etapp 1: installerar verktygen."
    update_plan.py PLAN step 1.2 doing --now "Installerar cargo-leptos."
    update_plan.py PLAN step 1.2 done
    update_plan.py PLAN proof P1.1 before ok   --out utdata.txt
    update_plan.py PLAN proof A2 after ok --img skarmdump.png --out -           (- läser från stdin)
    update_plan.py PLAN proof A3 after ok --video film.webm --out utdata.txt
    update_plan.py PLAN proof P1.1 after clear                                  (tar bort ett resultat som inte gäller längre)
    update_plan.py PLAN log Avvikelse "Vad som ändrades och varför." --stage 2

ok betyder att utfallet var det väntade. Ett förvillkor som föll som det skulle är alltså ok.
"""

import argparse
import base64
import json
import os
import re
import sys
from datetime import datetime
from pathlib import Path

MAX_OUT = 6000
# Bilder och filmer bäddas in i planen, som committas och läses om varannan sekund av öppna sidor.
MAX_MEDIA = 2_000_000
BLOCK = re.compile(r'(<script type="application/json" id="state">)(.*?)(</script>)', re.S)


def read_out(source):
    text = sys.stdin.read() if source == "-" else Path(source).read_text(encoding="utf-8", errors="replace")
    text = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", text).strip()
    if len(text) > MAX_OUT:
        # Felet står oftast sist i utdata från ett bygge.
        cut = len(text) - MAX_OUT
        text = f"{text[:1000]}\n[... {cut} tecken utelämnade ...]\n{text[-(MAX_OUT - 1000):]}"
    return text


def read_media(path, kinds):
    mime = kinds.get(path.suffix.lower())
    if not mime:
        sys.exit(f"{path}: filen ska sluta på {' eller '.join(kinds)}.")
    data = path.read_bytes()
    if len(data) > MAX_MEDIA:
        sys.exit(f"{path}: {len(data) // 1000} kB är för stort, gränsen är {MAX_MEDIA // 1000} kB. Beskär, minska bredden eller korta filmen.")
    return f"data:{mime};base64," + base64.b64encode(data).decode()


def planned_media(html, proof_id):
    """Beviset media enligt planen: Skärmdump, Film eller None."""
    start = re.search(rf"""\bid: ?['"]{re.escape(proof_id)}['"]""", html)
    if not start:
        sys.exit(f"Beviset {proof_id} finns inte i planen.")
    rest = html[start.end():]
    following = re.search(r"""\bid: ?['"]|\n\];""", rest)
    found = re.search(r"""\bmedia: ?['"]([^'"]+)""", rest[:following.start()] if following else rest)
    return found.group(1) if found else None


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("plan", type=Path)
    sub = p.add_subparsers(dest="what", required=True)
    phase = sub.add_parser("phase")
    phase.add_argument("value", choices=["plan", "building", "done"])
    step = sub.add_parser("step")
    step.add_argument("id")
    step.add_argument("value", choices=["todo", "doing", "done"])
    proof = sub.add_parser("proof")
    proof.add_argument("id")
    proof.add_argument("side", choices=["before", "after"])
    proof.add_argument("value", choices=["ok", "fail", "clear"])
    proof.add_argument("--out", help="fil med faktisk utdata, - för stdin")
    proof.add_argument("--img", type=Path, help="skärmdump, .png")
    proof.add_argument("--video", type=Path, help="film, .webm")
    log = sub.add_parser("log")
    log.add_argument("kind", choices=["Händelse", "Avvikelse", "Commit"])
    log.add_argument("text")
    log.add_argument("--stage", type=int)
    for s in (phase, step, proof, log):
        s.add_argument("--now", help="en mening om vad som pågår, annars visar sidan steget som pågår")
    a = p.parse_args()

    html = a.plan.read_text(encoding="utf-8")
    found = BLOCK.search(html)
    if not found:
        sys.exit(f"{a.plan}: hittar inget datablock med id state.")
    state = json.loads(found.group(2))
    at = datetime.now().strftime("%Y-%m-%d %H:%M")

    if a.what == "phase":
        state["phase"] = a.value
    elif a.what == "step":
        if not re.fullmatch(r"\d+\.\d+", a.id):
            sys.exit("Steget anges som etapp.steg, till exempel 1.2.")
        if a.value == "todo":
            state["steps"].pop(a.id, None)
        else:
            state["steps"][a.id] = a.value
        # Texten gällde det förra steget. Utan ny text visar sidan steget som pågår.
        state["now"] = ""
    elif a.what == "proof":
        media = planned_media(html, a.id)
        if a.value == "clear":
            state["proofs"].get(a.id, {}).pop(a.side, None)
        else:
            if not (a.out or a.img or a.video):
                sys.exit("Ett resultat kräver faktisk utdata (--out), en skärmdump (--img) eller en film (--video).")
            if a.side == "after" and a.value == "ok":
                if media == "Film" and not a.video:
                    sys.exit(f"{a.id} ska enligt planen bevisas med film (--video).")
                if media == "Skärmdump" and not (a.img or a.video):
                    sys.exit(f"{a.id} ska enligt planen bevisas med skärmdump (--img).")
            result = {"ok": a.value == "ok", "at": at}
            if a.out:
                result["out"] = read_out(a.out) or "(ingen utdata)"
            if a.img:
                result["img"] = read_media(a.img, {".png": "image/png"})
            if a.video:
                result["video"] = read_media(a.video, {".webm": "video/webm"})
            state["proofs"].setdefault(a.id, {})[a.side] = result
    else:
        state["log"].append({"at": at, "stage": a.stage, "kind": a.kind, "text": a.text})

    if a.now:
        state["now"] = a.now
    state["updated"] = at

    # "<" kodas, annars kan utdata som innehåller </script> avsluta blocket.
    block = "\n" + json.dumps(state, ensure_ascii=False, indent=2).replace("<", "\\u003c") + "\n"
    html = html[:found.start(2)] + block + html[found.end(2):]
    tmp = a.plan.with_name("." + a.plan.name + ".tmp")
    tmp.write_text(html, encoding="utf-8")
    os.replace(tmp, a.plan)


if __name__ == "__main__":
    main()
