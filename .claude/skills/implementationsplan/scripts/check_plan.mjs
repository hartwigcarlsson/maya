#!/usr/bin/env node
// Kontrollerar en plan mot sin spec och provkör sidan i headless Chromium,
// även direktuppdateringen. Planen själv ändras inte, provet görs på en kopia.
//
//   node check_plan.mjs docs/plans/002-inloggning.html [--screenshots KATALOG]
//
// Kräver Node 22 eller senare och Chromium eller Chrome. Felkod 1 betyder att
// något är fel. Felkod 2 betyder att ingen webbläsare hittades.

import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync, mkdirSync, renameSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
const shotsAt = args.indexOf('--screenshots');
const shotsDir = shotsAt === -1 ? null : resolve(args[shotsAt + 1]);
const planArg = args.find((a, i) => !a.startsWith('--') && (shotsAt === -1 || i !== shotsAt + 1));
if (!planArg) { console.error('Ange planen: node check_plan.mjs docs/plans/NNN-kort-namn.html'); process.exit(1); }
const planPath = resolve(planArg), name = basename(planPath);
const specPath = join(dirname(planPath), '..', 'specs', name);
const tokensPath = join(dirname(planPath), '..', 'design-system', 'tokens.css');

const failures = [];
const check = (ok, message) => { if (!ok) failures.push(message); };
const sleep = ms => new Promise(r => setTimeout(r, ms));
const html = readFileSync(planPath, 'utf8');

/* Filen i sig */
const left = [...new Set(html.match(/\[\[[\p{L}\d][^\]\n]*\]\]/gu) || [])];
check(!left.length, `${left.length} platshållare från mallen är kvar, till exempel ${left[0]}.`);
check(!/<link\b|<script\b[^>]*\bsrc\s*=|@import\b|url\(\s*['"]?(https?:)?\/\//i.test(html.split('</style>')[0]), 'Filen är inte fristående, den hämtar något utifrån.');
if (existsSync(tokensPath)) {
  const vars = text => Object.fromEntries([...text.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map(m => [m[1], m[2].trim().toLowerCase()]));
  const tokens = vars(readFileSync(tokensPath, 'utf8'));
  for (const [k, v] of Object.entries(vars(html.split('</style>')[0])))
    check(!(k in tokens) || tokens[k] === v, `${k} är ${v} men tokens.css säger ${tokens[k]}. Kopiera värdet på nytt.`);
}

/* Krav, acceptanspunkter och risker i specen */
let wanted = [];
check(existsSync(specPath), `Hittar inte specen ${specPath}. Planen ska heta likadant som specen.`);
if (existsSync(specPath)) {
  const spec = readFileSync(specPath, 'utf8');
  const ids = section => [...(spec.split(`<section id="${section}">`)[1] || '').split('</section>')[0].matchAll(/<td class="id">([^<]+)<\/td>/g)].map(m => m[1]);
  const reqs = ids('krav');
  // Har specen ett eget kravområde med bokstaven A heter acceptanspunkterna AT1, AT2 ...
  const prefix = reqs.some(r => /^A\d/.test(r)) ? 'AT' : 'A';
  wanted = [...reqs, ...ids('acceptans').map(n => prefix + n), ...ids('risker')];
  check(reqs.length > 0, 'Hittade inga krav i specen.');
}

const browser = ['chromium', 'chromium-browser', 'google-chrome-stable', 'google-chrome']
  .find(b => spawnSync('which', [b]).status === 0);
if (!browser) {
  failures.forEach(f => console.log('FEL      ' + f));
  console.error('Hittade varken Chromium eller Chrome. Kravtäckning och sida är inte kontrollerade.');
  process.exit(2);
}

const work = mkdtempSync(join(tmpdir(), 'maya-plan-'));
const copy = join(work, 'plan.html');
writeFileSync(copy, html);
const profile = join(work, 'profil');
const chrome = spawn(browser, [
  '--headless', '--disable-gpu', '--hide-scrollbars', '--no-first-run',
  '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank',
], { stdio: 'ignore' });

try {
  let port = null;
  for (let i = 0; i < 80 && !port; i++) {
    const file = join(profile, 'DevToolsActivePort');
    if (existsSync(file)) port = readFileSync(file, 'utf8').split('\n')[0].trim();
    if (!port) await sleep(125);
  }
  if (!port) throw new Error('Chromium startade inte.');
  let targets = null;
  for (let i = 0; i < 40 && !targets; i++) {
    try { targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); } catch { await sleep(125); }
  }
  const ws = new WebSocket(targets.find(t => t.type === 'page').webSocketDebuggerUrl);
  await new Promise((ok, fail) => { ws.addEventListener('open', ok); ws.addEventListener('error', fail); });

  let nextId = 0;
  const pending = new Map(), exceptions = [];
  ws.addEventListener('message', m => {
    const d = JSON.parse(m.data);
    if (pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
    if (d.method === 'Runtime.exceptionThrown') exceptions.push(d.params.exceptionDetails.exception?.description || d.params.exceptionDetails.text);
  });
  const send = (method, params = {}) => new Promise(r => { pending.set(++nextId, r); ws.send(JSON.stringify({ id: nextId, method, params })); });
  const run = async expression => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text);
    return r.result.result.value;
  };
  const size = (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  const shot = async (file, width) => {
    if (!shotsDir) return;
    mkdirSync(shotsDir, { recursive: true });
    await size(width, 1000); await sleep(200);
    // Högre bilder än så går inte att läsa. Därför delas sidan upp.
    const total = await run('document.documentElement.scrollHeight');
    for (let y = 0, n = 1; y < total; y += 2400, n++) {
      const r = await send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { x: 0, y, width, height: Math.min(2400, total - y), scale: 1 } });
      writeFileSync(join(shotsDir, `${file}-${n}.png`), Buffer.from(r.result.data, 'base64'));
    }
  };
  const until = async (expression, ms = 8000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(200)) if (await run(expression)) return true;
    return false;
  };

  await send('Runtime.enable');
  await send('Page.enable');
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await size(1280, 1000);
  await send('Page.navigate', { url: pathToFileURL(copy).href });
  await sleep(800);
  if (exceptions.length) throw new Error('Sidan kraschar: ' + exceptions[0]);

  /* Innehållet */
  const plan = await run('({ file: PLAN.file, number: PLAN.number, groups: REQ_GROUPS.flatMap(g => g[1]), stages: STAGES })');
  check(plan.file === name, `PLAN.file är ${plan.file} men filen heter ${name}.`);
  check(plan.number === name.slice(0, 3), `PLAN.number ska vara ${name.slice(0, 3)}.`);
  const proofs = plan.stages.flatMap(s => s.proofs), proven = new Set(proofs.flatMap(p => p.reqs));
  const missing = (a, b) => a.filter(x => !b.includes(x));
  const say = list => list.join(', ');
  let d = missing(wanted, plan.groups); check(!d.length, `Saknas i REQ_GROUPS: ${say(d)}.`);
  d = missing(plan.groups, wanted); check(!d.length, `Finns i REQ_GROUPS men inte i specen: ${say(d)}.`);
  d = missing(wanted, [...proven]); check(!d.length, `Saknar bevis: ${say(d)}.`);
  d = missing([...proven], wanted); check(!d.length, `Bevisen hänvisar till krav som inte finns i specen: ${say(d)}.`);
  const seen = new Set();
  plan.stages.forEach((s, i) => {
    check(s.steps.length && s.files && s.proofs.length, `Etapp ${i + 1} saknar steg, filer eller bevis.`);
    for (const p of s.proofs) {
      check(!seen.has(p.id), `Beviset ${p.id} finns två gånger.`); seen.add(p.id);
      check(p.id.startsWith('A') || p.id.startsWith(`P${i + 1}.`), `Beviset ${p.id} ligger i etapp ${i + 1}.`);
      check(p.cmd && p.before && p.after && p.before !== p.after, `Beviset ${p.id} behöver kommando och olika för- och eftervillkor.`);
    }
  });
  // Tillståndet får bara ha steg och bevis som finns i planen, annars räknar mätarna fel.
  const current = JSON.parse(html.match(/<script type="application\/json" id="state">([\s\S]*?)<\/script>/)[1]);
  const steps = new Set(plan.stages.flatMap((s, i) => s.steps.map((_, j) => `${i + 1}.${j + 1}`)));
  d = Object.keys(current.steps ?? {}).filter(k => !steps.has(k));
  check(!d.length, `Tillståndet har steg som inte finns i planen: ${d.join(', ')}.`);
  d = Object.keys(current.proofs ?? {}).filter(k => !seen.has(k));
  check(!d.length, `Tillståndet har bevis som inte finns i planen: ${d.join(', ')}.`);
  for (const p of proofs)
    check(p.media === undefined || ['Skärmdump', 'Film'].includes(p.media), `Beviset ${p.id} har media "${p.media}". Det ska vara Skärmdump, Film eller utelämnas.`);
  // Om ett bevis går att visa i bild avgör den som skriver planen. Listan gör valet synligt.
  const noMedia = plan.stages.at(-1).proofs.filter(p => !p.media).map(p => p.id);
  if (noMedia.length) console.log(`VARNING  Slutprovet har bevis utan skärmdump eller film: ${say(noMedia)}. Går något av dem att visa i webbläsaren?`);
  check(await run(`(() => { const i = [...document.querySelectorAll('[id]')].map(e => e.id); return new Set(i).size === i.length; })()`), 'Samma id används flera gånger på sidan.');

  /* Layout */
  await run(`document.getElementById('open-all').click()`);
  await shot('bred', 1280);
  await shot('smal', 400);
  await size(400, 1000); await sleep(200);
  check(await run('document.documentElement.scrollWidth <= innerWidth'), 'Sidan går att skrolla i sidled på smal skärm.');
  // Läget och innehållet står kvar i sidled på bred skärm. På smal skärm står raden med var man är kvar överst.
  const inView = id => `(() => { const r = document.getElementById('${id}').getBoundingClientRect(); return r.top >= 0 && r.top < 80 && r.bottom > r.top; })()`;
  const marked = `(() => { const a = document.querySelector('#tree a[aria-current="location"]'); if (!a) return false;
    const t = document.getElementById(decodeURIComponent(a.hash.slice(1))).getBoundingClientRect(); return t.top <= 260 && t.bottom > 0; })()`;
  for (const width of [400, 1000, 1280]) {
    await size(width, 1000);
    await run(`scrollTo({ top: document.documentElement.scrollHeight / 2, behavior: 'instant' })`); await sleep(300);
    check(await run(`document.querySelector('.nav').getBoundingClientRect().bottom <= 0`), `Menyn skrollar inte bort, ${width} px bred.`);
    if (width === 400) check(await run(`document.getElementById('toc').getBoundingClientRect().top === 0 && document.getElementById('here').textContent !== 'Början av planen'`), 'Raden med var man är på sidan står inte kvar överst på smal skärm.');
    else {
      // Under 1200 px står läget överst i vänster spalt, med innehållet under.
      const stuck = width < 1200 ? ['laget'] : ['toc', 'laget'];
      check((await Promise.all(stuck.map(id => run(inView(id))))).every(Boolean) && await run(`(() => { const r = document.getElementById('meters').getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`), `Innehållet eller läget står inte kvar när sidan skrollas, ${width} px bred.`);
      check(await until(marked, 3000), `Innehållet markerar inte det som läses, ${width} px bred.`);
    }
    check(await run(`document.getElementById('plan-bar').classList.contains('plan-bar--on')`), `Planens namn syns inte överst när rubriken har skrollat bort, ${width} px bred.`);
  }
  // Ett klick i innehållet går till beviset, som hamnar nedanför remsan med planens namn, och markeras.
  const target = plan.stages.at(-1).proofs.at(-1).id;
  await run(`scrollTo({ top: 0, behavior: 'instant' }); document.querySelector('#tree a[href="#' + CSS.escape(${JSON.stringify(target)}) + '"]').click()`);
  check(await until(`(() => { const t = document.getElementById(${JSON.stringify(target)}).getBoundingClientRect().top;
    return t >= document.querySelector('.plan-bar__inner').getBoundingClientRect().bottom - 1 && t < 200
      && document.querySelector('#tree a[aria-current="location"]')?.hash === '#' + ${JSON.stringify(target)}; })()`, 4000), `Ett klick i innehållet på ${target} går inte dit, eller markerar det inte.`);
  await run(`scrollTo({ top: 0, behavior: 'instant' })`);

  /* Direktuppdatering */
  const write = text => { writeFileSync(copy + '.tmp', text); renameSync(copy + '.tmp', copy); };
  const block = /(<script type="application\/json" id="state">)([\s\S]*?)(<\/script>)/;
  const state = JSON.parse(html.match(block)[2]);
  const id = proofs[0].id;
  Object.assign(state, { phase: 'building', now: 'PROV PÅGÅR' });
  state.steps['1.1'] = 'doing';
  state.proofs[id] = { ...state.proofs[id], before: { ok: true, at: '00:00', out: '</script><b>prov</b>' } };
  const building = html.replace(block, (_, a, b, c) => a + JSON.stringify(state).replaceAll('<', '\\u003c') + c);
  await run(`window.marker = 1; const c = document.getElementById('comment'); c.focus(); c.value = 'prov'; c.dispatchEvent(new Event('input'));`);
  // En plan som byggs har redan fasen building. Då skrivs fasen plan först, så att provet
  // ändrar fasen och den ska blinka till.
  if (JSON.parse(html.match(block)[2]).phase === 'building') {
    const planned = { ...JSON.parse(html.match(block)[2]), phase: 'plan' };
    write(html.replace(block, (_, a, b, c) => a + JSON.stringify(planned).replaceAll('<', '\\u003c') + c));
    check(await until(`document.getElementById('phase').textContent === 'Inte påbörjad'`), 'Ett ändrat tillstånd visas inte av sig självt.');
    await sleep(2600);
  }
  write(building);
  check(await until(`document.getElementById('now-text').textContent.includes('PROV PÅGÅR')`), 'Ett ändrat tillstånd visas inte av sig självt.');
  check(await run(`document.getElementById(${JSON.stringify(id)}).textContent.includes('</script><b>prov</b>')`), 'Utdata visas inte ordagrant.');
  // Det som ändrades blinkar till, och det som inte ändrades gör det inte.
  check(await run(`(() => { const f = n => n?.classList.contains('flash'); const step = document.querySelector('#etapp-1 .step');
    return f(step) && f(document.getElementById('phase')) && f(document.getElementById(${JSON.stringify(id)}).querySelector('.side'))
      && !f(document.querySelector('#etapp-1 .step:nth-child(2)')); })()`), 'Det som ändrades blinkar inte till, eller något annat blinkar.');
  check(await run(`window.marker === 1 && document.activeElement.id === 'comment'`), 'Sidan laddades om fast bara tillståndet ändrades.');
  // Etapp 1 blir klar utan att något i etapp 2 är markerat. Sidan ska ändå gå vidare av sig själv.
  const finished = structuredClone(state);
  finished.now = '';
  plan.stages[0].steps.forEach((_, i) => { finished.steps[`1.${i + 1}`] = 'done'; });
  for (const p of plan.stages[0].proofs) finished.proofs[p.id] = { before: { ok: true, at: '00:00', out: 'prov' }, after: { ok: true, at: '00:00', out: 'prov' } };
  for (const k of Object.keys(finished.steps)) if (!k.startsWith('1.')) delete finished.steps[k];
  write(html.replace(block, (_, a, b, c) => a + JSON.stringify(finished).replaceAll('<', '\\u003c') + c));
  check(await until(`document.getElementById('etapp-2').open && !document.getElementById('etapp-1').open`), 'Nästa etapp öppnas inte när den förra blir klar.');
  check(await run(`document.getElementById('now-text').textContent.startsWith('Etapp 2: ')`), 'Läget visar inte nästa etapp när den förra blir klar.');
  write(building); await sleep(2500);
  writeFileSync(copy, building.slice(0, building.indexOf('id="state">') + 60)); await sleep(2500);
  check(await run('window.marker === 1'), 'En halvskriven fil stör sidan.');
  write(building.replace("<script id=\"plan-data\">", "<script id=\"plan-data\">\n// ändrad"));
  check(await until('window.marker === undefined'), 'En ändrad plan laddas inte om.');
  await sleep(1000);
  check(await run(`document.getElementById('comment').value === 'prov'`), 'Kommentaren försvann vid omladdning.');
  await run('window.marker = 2'); await sleep(4500);
  check(await run('window.marker === 2'), 'Sidan laddar om sig gång på gång.');
  check(!exceptions.length, 'Fel i konsolen: ' + exceptions[0]);

  console.log(`${plan.stages.length} etapper, ${proofs.length} bevis, ${wanted.length} krav, acceptanspunkter och risker.`);
} catch (e) {
  failures.push(e.message);
} finally {
  const gone = new Promise(r => chrome.once('exit', r));
  chrome.kill();
  await Promise.race([gone, sleep(3000)]);
  rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

failures.forEach(f => console.log('FEL      ' + f));
console.log(failures.length ? `\n${failures.length} fel.` : 'Inga fel.');
process.exitCode = failures.length ? 1 : 0;
