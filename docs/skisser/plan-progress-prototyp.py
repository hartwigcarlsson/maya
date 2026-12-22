"""Bygger docs/skisser/plan-progress-prototyp.html: plan 003 i skillens mall, i ett läge mitt i etapp 3 och med ett kommentarsläge.

    python3 docs/skisser/plan-progress-prototyp.py           bygger prototypen
    python3 docs/skisser/plan-progress-prototyp.py KATALOG   lägger dessutom plan 003 i mallen, utan ändrat läge,
                                                             i KATALOG/plans med specen och tokens bredvid, för check_plan.mjs

Sidans kod kommer från mallen. Ändra den där och bygg om prototypen.
"""
import json, os, re, shutil, sys

root = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..'))
template = open(f'{root}/.claude/skills/implementationsplan/assets/plan-template.html').read()
plan = open(f'{root}/docs/plans/003-registrera-foretag.html').read()


def block(html, pattern):
    m = re.search(pattern, html, re.S)
    assert m, pattern
    return m


# Planens innehåll, titel och läge i mallens kod.
PARTS = [r'<title>.*?</title>', r'<script type="application/json" id="state">.*?</script>', r'<script id="plan-data">.*?</script>']
s = template
for pattern in PARTS:
    t = block(s, pattern)
    s = s[:t.start()] + block(plan, pattern).group(0) + s[t.end():]
assert '[[' not in s.split('<script id="page-code">')[0].split('<script id="plan-data">')[1]

if len(sys.argv) > 1:
    out = os.path.abspath(sys.argv[1])
    for d in ['plans', 'specs', 'design-system']:
        os.makedirs(f'{out}/{d}', exist_ok=True)
    open(f'{out}/plans/003-registrera-foretag.html', 'w').write(s)
    shutil.copy(f'{root}/docs/specs/003-registrera-foretag.html', f'{out}/specs/')
    shutil.copy(f'{root}/docs/design-system/tokens.css', f'{out}/design-system/')
    print('plan 003 i mallen:', f'{out}/plans/003-registrera-foretag.html')


def sub(old, new, count=1):
    global s
    n = s.count(old)
    assert n == count, (n, old[:80])
    s = s.replace(old, new)


# ---------- Läget mitt i etapp 3 ----------
m = re.search(r'(<script type="application/json" id="state">\n)(.*?)(\n</script>)', s, re.S)
st = json.loads(m.group(2))
steps = {k: 'done' for k in st['steps'] if k[0] in '12'}
steps.update({'3.1': 'done', '3.2': 'done', '3.3': 'done', '3.4': 'doing'})
proofs = {}
for k, v in st['proofs'].items():
    if k.startswith(('P1.', 'P2.')) or k in ('P3.1', 'P3.2'):
        proofs[k] = v
    elif k.startswith(('P3.', 'P6.', 'A')):  # förvillkoren för slutprovet körs före etapp 1
        proofs[k] = {'before': v['before']}
new_state = {
    'phase': 'building', 'now': '', 'updated': '2026-12-21 17:06', 'steps': steps, 'proofs': proofs,
    'log': [e for e in st['log'] if (e['at'], e['stage'] or 0) <= ('2026-12-21 17:05', 3) and e['at'] <= '2026-12-21 17:05'],
}
text = json.dumps(new_state, ensure_ascii=False, indent=1).replace('<', '\\u003c')
s = s[:m.start(2)] + text + s[m.end(2):]


REVIEW = r'''
<!-- KOMMENTARER: bara i prototypen. Väljer en del av sidan, sparar kommentarer i webbläsaren och gör en prompt till Claude Code. -->
<div id="review">
  <button class="button review__fab" id="rv-fab" type="button" aria-expanded="false" aria-controls="rv-panel">Kommentarer <span class="chip" id="rv-count">0</span></button>
  <section class="review__panel" id="rv-panel" aria-labelledby="rv-h" hidden>
    <div class="review__head"><h2 id="rv-h">Kommentarer</h2><button class="button button--link" id="rv-close" type="button">Stäng</button></div>
    <p class="muted">Välj en del av sidan och skriv vad du vill ändra. Kopiera sedan prompten och klistra in den i Claude Code. Kommentarerna sparas i webbläsaren och ligger kvar när prototypen byggs om.</p>
    <div><button class="button button--primary" id="rv-pick" type="button">Välj en del att kommentera</button></div>
    <div class="review__editor" id="rv-editor" hidden>
      <div class="review__what" id="rv-what"></div>
      <label class="field">Kommentar<textarea id="rv-text"></textarea></label>
      <div class="review__row"><button class="button button--primary" id="rv-save" type="button">Spara kommentaren</button><button class="button" id="rv-cancel" type="button">Avbryt</button></div>
    </div>
    <ol class="review__list" id="rv-list"></ol>
    <label class="field">Övrigt om prototypen<textarea id="rv-general"></textarea></label>
    <label class="field">Prompt att klistra in<textarea id="rv-prompt" readonly></textarea></label>
    <div class="review__row"><button class="button button--primary" id="rv-copy" type="button">Kopiera prompten</button><button class="button" id="rv-clear" type="button">Töm kommentarerna</button></div>
  </section>
  <div class="review__bar" id="rv-bar" role="status" hidden>Klicka på det du vill kommentera, eller tryck Enter för det som har fokus. <button class="button" id="rv-stop" type="button">Avbryt</button></div>
  <div class="review__hover" id="rv-hover" hidden><span id="rv-hover-label"></span></div>
</div>
<style id="review-style">
  .review__fab { position: fixed; right: 16px; bottom: 16px; z-index: 30; height: 40px; gap: 8px; box-shadow: var(--shadow-card); }
  .review__panel { position: fixed; right: 16px; bottom: 16px; z-index: 30; width: min(420px, calc(100vw - 32px)); max-height: calc(100dvh - 32px); overflow: auto; overscroll-behavior: contain; background: var(--color-surface); border: 1px solid var(--color-border-strong); border-radius: var(--radius-card); box-shadow: var(--shadow-card); padding: 16px; display: flex; flex-direction: column; gap: 12px; font-size: 14px; }
  .review__head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .review__head h2 { font-size: 18px; }
  .review__row { display: flex; flex-wrap: wrap; gap: 8px; }
  .review__what { background: var(--color-surface-subtle); border: 1px solid var(--color-border-subtle); border-radius: var(--radius-control); padding: 8px 10px; display: flex; flex-direction: column; gap: 2px; }
  .review__editor { display: flex; flex-direction: column; gap: 10px; }
  .review__list { list-style: none; padding: 0; margin: 0; max-width: none; display: flex; flex-direction: column; gap: 8px; }
  .review__item { border: 1px solid var(--color-border-subtle); border-radius: var(--radius-control); padding: 10px 12px; display: flex; flex-direction: column; gap: 4px; }
  .review__meta { font: 12px/1.45 var(--font-code); color: var(--color-foreground-muted); overflow-wrap: anywhere; }
  .review__item .review__row { gap: 2px 4px; margin-left: -6px; }
  .review__hover { position: fixed; z-index: 29; pointer-events: none; border: 2px solid var(--color-primary); border-radius: 6px; }
  .review__hover span { position: absolute; left: -2px; bottom: 100%; margin-bottom: 4px; padding: 2px 8px; border-radius: 4px; background: var(--color-primary); color: var(--color-primary-foreground); font-size: 12px; white-space: nowrap; }
  .review__bar { position: fixed; left: 50%; bottom: 16px; translate: -50% 0; z-index: 30; width: max-content; max-width: calc(100vw - 32px); display: flex; align-items: center; gap: 12px; padding: 6px 6px 6px 16px; border-radius: var(--radius-pill); background: var(--color-selected); color: var(--color-selected-foreground); font-size: 14px; box-shadow: var(--shadow-card); }
  .review__bar .button { height: 32px; }
  [data-review] { outline: 2px dashed var(--color-warning-fg); outline-offset: 2px; }
  .review--picking, .review--picking * { cursor: crosshair !important; }
  #review .chip { height: 20px; }
</style>
<script id="review-code">
'use strict';
(() => {
  if (new URLSearchParams(location.search).has('probe')) return;
  const $ = id => document.getElementById(id);
  const KEY = 'maya-prototyp-plan-progress-kommentarer';
  let data = { items: [], general: '' };
  try { data = { ...data, ...JSON.parse(localStorage.getItem(KEY) || '{}') }; } catch { /* trasigt lager: börja om */ }
  const save = () => { try { localStorage.setItem(KEY, JSON.stringify(data)); } catch { /* sparas inte */ } };
  let picking = false, draft = null, editing = -1;

  const short = (t, n = 120) => { t = (t || '').replace(/\s+/g, ' ').trim(); return t.length > n ? t.slice(0, n - 1) + '…' : t; };
  function selector(el) {
    const parts = [];
    for (let e = el; e && e.nodeType === 1 && e !== document.body; e = e.parentElement) {
      if (e.id) { parts.unshift('#' + CSS.escape(e.id)); break; }
      const tag = e.tagName.toLowerCase(), same = [...(e.parentElement?.children || [])].filter(c => c.tagName === e.tagName);
      parts.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(e) + 1})` : tag);
    }
    return parts.join(' > ');
  }
  function describe(el) {
    const where = [];
    if (el.closest('.toc')) where.push('Innehåll, vänster spalt');
    else if (el.closest('.status')) where.push('Läget, höger spalt');
    else if (el.closest('header.nav')) where.push('Toppmenyn');
    else if (el.closest('main')) where.push('Planen');
    const sec = el.closest('main > section, main > .intro');
    if (sec) where.push(short(sec.querySelector('h1, h2')?.textContent || sec.id, 50));
    const stage = el.closest('details.stage');
    if (stage) where.push('Etapp ' + stage.id.slice(6));
    const proof = el.closest('article.proof');
    if (proof) where.push('Bevis ' + proof.id);
    const row = el.closest('.tree li')?.querySelector(':scope > .tree__row > a');
    if (row) where.push('Raden "' + short(row.textContent, 60) + '"');
    const cls = (el.getAttribute('class') || '').trim();
    return { where: where.join(' › ') || 'Sidan', element: el.tagName.toLowerCase() + (cls ? '.' + cls.split(/\s+/).join('.') : ''), selector: selector(el), text: short(el.innerText ?? el.textContent) };
  }
  const targetOf = e => {
    let t = e.target;
    if (!(t instanceof Element) || t.closest('#review')) return null;
    t = t.closest('svg') || t;
    return t === document.documentElement || t === document.body ? null : t;
  };

  function el(tag, attrs, ...children) {
    const n = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) k.startsWith('on') ? n.addEventListener(k.slice(2), v) : n.setAttribute(k, v);
    n.append(...children.filter(c => c != null));
    return n;
  }
  const whatBox = d => [el('strong', null, d.where), el('span', { class: 'review__meta' }, d.element), d.text ? el('span', { class: 'muted' }, '"' + d.text + '"') : null];

  function setPicking(on) {
    picking = on;
    document.documentElement.classList.toggle('review--picking', on);
    $('rv-bar').hidden = !on;
    $('rv-panel').hidden = on || $('rv-panel').dataset.open !== '1';
    $('rv-fab').hidden = on || !$('rv-panel').hidden;
    if (!on) $('rv-hover').hidden = true;
  }
  function openPanel(on) {
    $('rv-panel').dataset.open = on ? '1' : '';
    $('rv-panel').hidden = !on;
    $('rv-fab').hidden = on;
    $('rv-fab').setAttribute('aria-expanded', String(on));
    if (on) $('rv-pick').focus(); else $('rv-fab').focus();
  }
  function edit(d, index) {
    draft = d; editing = index;
    $('rv-what').replaceChildren(...whatBox(d).filter(Boolean));
    $('rv-text').value = index >= 0 ? data.items[index].comment : '';
    $('rv-editor').hidden = false;
    $('rv-save').textContent = index >= 0 ? 'Spara ändringen' : 'Spara kommentaren';
    $('rv-text').focus();
  }
  function choose(t) { setPicking(false); openPanel(true); edit({ ...describe(t), width: innerWidth }, -1); }
  function find(c) { try { return document.querySelector(c.selector); } catch { return null; } }
  function show(c) {
    const t = find(c);
    if (!t) return;
    t.closest('details')?.setAttribute('open', '');
    t.scrollIntoView({ block: 'center' });
    t.classList.remove('flash'); void t.offsetWidth; t.classList.add('flash');
  }

  function render() {
    document.querySelectorAll('[data-review]').forEach(n => n.removeAttribute('data-review'));
    data.items.forEach((c, i) => find(c)?.setAttribute('data-review', String(i + 1)));
    $('rv-count').textContent = String(data.items.length);
    $('rv-list').replaceChildren(...data.items.map((c, i) => el('li', { class: 'review__item' },
      el('strong', null, `${i + 1}. ${c.where}`),
      el('span', { class: 'review__meta' }, c.element),
      el('span', null, c.comment),
      el('div', { class: 'review__row' },
        el('button', { class: 'button button--link', type: 'button', onclick: () => show(c) }, 'Visa'),
        el('button', { class: 'button button--link', type: 'button', onclick: () => edit(c, i) }, 'Ändra'),
        el('button', { class: 'button button--link', type: 'button', onclick: () => { data.items.splice(i, 1); save(); render(); } }, 'Ta bort')))));
    const lines = ['Kommentarer på prototypen docs/skisser/plan-progress-prototyp.html',
      `Prototypen byggs av docs/skisser/plan-progress-prototyp.py. När prompten kopierades var fönstret ${innerWidth} × ${innerHeight} px och läsmarkeringen stod på "${$('here')?.textContent || ''}".`, ''];
    data.items.forEach((c, i) => lines.push(`${i + 1}. ${c.where}`, `   Del: ${c.element}`, `   Selector: ${c.selector}`,
      ...(c.text ? [`   Text på sidan: "${c.text}"`] : []), `   Fönsterbredd: ${c.width} px`, `   Kommentar: ${c.comment.replace(/\n/g, '\n   ')}`, ''));
    if (data.general.trim()) lines.push('Övrigt:', data.general.trim(), '');
    lines.push('Uppdatera prototypen efter kommentarerna. Ändra inte skillens mall.');
    $('rv-prompt').value = data.items.length || data.general.trim() ? lines.join('\n') : '';
  }

  document.addEventListener('pointermove', e => {
    if (!picking) return;
    const t = targetOf(e);
    if (!t) { $('rv-hover').hidden = true; return; }
    const r = t.getBoundingClientRect(), h = $('rv-hover');
    Object.assign(h.style, { left: r.left - 3 + 'px', top: r.top - 3 + 'px', width: r.width + 6 + 'px', height: r.height + 6 + 'px' });
    $('rv-hover-label').textContent = describe(t).where;
    h.hidden = false;
  }, true);
  for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup'])
    document.addEventListener(type, e => { if (picking && targetOf(e)) { e.preventDefault(); e.stopPropagation(); } }, true);
  document.addEventListener('click', e => {
    if (!picking) return;
    const t = targetOf(e);
    if (!t) return;
    e.preventDefault(); e.stopPropagation();
    choose(t);
  }, true);
  document.addEventListener('keydown', e => {
    if (picking && e.key === 'Escape') { e.preventDefault(); setPicking(false); openPanel(true); return; }
    if (picking && e.key === 'Enter' && !document.activeElement.closest('#review')) { e.preventDefault(); e.stopPropagation(); choose(document.activeElement); return; }
    if (!picking && e.key === 'Escape' && !$('rv-panel').hidden) openPanel(false);
  }, true);
  addEventListener('scroll', () => { $('rv-hover').hidden = true; }, true);

  $('rv-fab').addEventListener('click', () => openPanel(true));
  $('rv-close').addEventListener('click', () => openPanel(false));
  $('rv-pick').addEventListener('click', () => { $('rv-editor').hidden = true; setPicking(true); });
  $('rv-stop').addEventListener('click', () => { setPicking(false); openPanel(true); });
  $('rv-cancel').addEventListener('click', () => { $('rv-editor').hidden = true; draft = null; });
  $('rv-save').addEventListener('click', () => {
    const comment = $('rv-text').value.trim();
    if (!comment) { $('rv-text').focus(); return; }
    if (editing >= 0) data.items[editing].comment = comment;
    else data.items.push({ ...draft, comment });
    save(); render();
    $('rv-editor').hidden = true; draft = null;
    $('rv-pick').focus();
  });
  $('rv-general').value = data.general;
  $('rv-general').addEventListener('input', e => { data.general = e.target.value; save(); render(); });
  $('rv-copy').addEventListener('click', async e => {
    render();
    const b = e.currentTarget;
    let ok = true;
    try { await navigator.clipboard.writeText($('rv-prompt').value); } catch { $('rv-prompt').select(); ok = document.execCommand('copy'); }
    b.textContent = ok ? 'Kopierat' : 'Gick inte att kopiera';
    setTimeout(() => { b.textContent = 'Kopiera prompten'; }, 1600);
  });
  $('rv-clear').addEventListener('click', () => { if (confirm('Ta bort alla kommentarer?')) { data = { items: [], general: '' }; $('rv-general').value = ''; save(); render(); } });
  // Trädet och etapperna ritas av planens kod. Vänta tills de finns innan kommentarerna markeras.
  requestAnimationFrame(() => requestAnimationFrame(render));
})();
</script>
'''

sub('<main class="doc">\n', '<main class="doc">\n  <p class="proto-note">Prototyp av A2 i <a href="plan-progress.html">skisserna</a>. Innehållet är plan 003, och datablocket är som det såg ut mitt i etapp 3. Sidan uppdaterar sig själv som en vanlig plan.</p>\n')
sub('</style>\n</head>', '  .proto-note { padding: 10px 14px; border: 1px dashed var(--color-border-strong); border-radius: var(--radius-control); font-size: 14px; color: var(--color-foreground-secondary); }\n</style>\n</head>')
sub('</body>', REVIEW + '</body>')
sub('<title>Maya – plan 003', '<title>Maya – prototyp: plan 003')

open(f'{root}/docs/skisser/plan-progress-prototyp.html', 'w').write(s)
print('ok', len(s))
