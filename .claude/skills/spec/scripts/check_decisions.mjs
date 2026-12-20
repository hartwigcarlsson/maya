#!/usr/bin/env node
// Provkör en beslutssida i headless Chromium: väljer, kommenterar, kopierar,
// laddar om och rensar, och kontrollerar att prompten blir rätt.
//
//   node check_decisions.mjs docs/specs/002-beslut.html [--screenshots KATALOG]
//
// Kräver Node 22 eller senare och Chromium eller Chrome. Felkod 1 betyder att
// något på sidan är fel. Felkod 2 betyder att ingen webbläsare hittades, och
// då får sidan provas för hand i stället.

import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
const shotsAt = args.indexOf('--screenshots');
const shotsDir = shotsAt === -1 ? null : resolve(args[shotsAt + 1]);
const page = args.find((a, i) => !a.startsWith('--') && (shotsAt === -1 || i !== shotsAt + 1));
if (!page) {
  console.error('Ange beslutssidan: node check_decisions.mjs docs/specs/NNN-beslut.html');
  process.exit(1);
}

const browser = ['chromium', 'chromium-browser', 'google-chrome-stable', 'google-chrome']
  .find(name => spawnSync('which', [name]).status === 0);
if (!browser) {
  console.error('Hittade varken Chromium eller Chrome. Prova sidan för hand i stället.');
  process.exit(2);
}

const failures = [];
const check = (ok, message) => { if (!ok) failures.push(message); };
const sleep = ms => new Promise(r => setTimeout(r, ms));

const profile = mkdtempSync(join(tmpdir(), 'maya-beslut-'));
const chrome = spawn(browser, [
  '--headless', '--disable-gpu', '--hide-scrollbars', '--no-first-run',
  '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--window-size=1400,1000', 'about:blank',
], { stdio: 'ignore' });

try {
  // Chromium skriver porten den valde i en fil i profilen.
  let port = null;
  for (let i = 0; i < 80 && !port; i++) {
    const file = join(profile, 'DevToolsActivePort');
    if (existsSync(file)) port = readFileSync(file, 'utf8').split('\n')[0].trim();
    else await sleep(125);
  }
  if (!port) throw new Error('Chromium startade inte.');

  let targets = null;
  for (let i = 0; i < 40 && !targets; i++) {
    try { targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); } catch { await sleep(125); }
  }
  const ws = new WebSocket(targets.find(t => t.type === 'page').webSocketDebuggerUrl);
  await new Promise((ok, fail) => { ws.addEventListener('open', ok); ws.addEventListener('error', fail); });

  let nextId = 0;
  const pending = new Map();
  const exceptions = [];
  ws.addEventListener('message', m => {
    const d = JSON.parse(m.data);
    if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
    if (d.method === 'Runtime.exceptionThrown') {
      const e = d.params.exceptionDetails;
      exceptions.push(e.exception?.description || e.text);
    }
  });
  const send = (method, params = {}) => new Promise(r => {
    const id = ++nextId;
    pending.set(id, r);
    ws.send(JSON.stringify({ id, method, params }));
  });
  const run = async expression => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text);
    return r.result.result.value;
  };
  const shot = async (name, width, height) => {
    if (!shotsDir) return;
    mkdirSync(shotsDir, { recursive: true });
    await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    const r = await send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(join(shotsDir, name + '.png'), Buffer.from(r.result.data, 'base64'));
  };

  await send('Runtime.enable');
  await send('Page.enable');
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await send('Page.navigate', { url: pathToFileURL(resolve(page)).href });
  await sleep(700);

  // Hjälpfunktioner som körs i sidan.
  await run(`window.__t = {
    ids: () => [...document.querySelectorAll('#decisions .card__id')].map(n => n.textContent),
    choices: id => [...document.querySelectorAll('input[name="' + id + '"]')].map(n => n.value),
    pick: (id, value) => document.querySelector('input[name="' + id + '"][value="' + value + '"]').click(),
    comment: (index, text) => { const t = document.querySelectorAll('#decisions textarea')[index]; t.value = text; t.dispatchEvent(new Event('input', { bubbles: true })); },
    prompt: () => document.getElementById('prompt').value,
    progress: () => document.getElementById('progress').textContent,
    chips: () => [...document.querySelectorAll('.card__head .chip')].map(n => n.textContent),
  }; true`);

  const ids = await run('__t.ids()');
  check(ids.length > 0, 'Sidan visar inga beslut.');
  const n = ids.length;

  // Från början: inget valt.
  check(await run('__t.prompt()') === '', 'Prompten ska vara tom innan något är valt.');
  check(await run(`document.getElementById('copy').disabled`), 'Kopieringsknappen ska vara avstängd innan något är valt.');
  check(await run('__t.progress()') === `0 av ${n} beslutade`, 'Räknaren ska börja på 0.');
  check(await run(`document.title`).then(t => /spec \d{3}: Beslut/.test(t)), 'Sidans titel sattes inte från SPEC.');
  await shot('beslut-start', 1400, 1000);

  // Varje val i varje beslut ger rätt rad i prompten.
  for (const id of ids) {
    const choices = await run(`__t.choices(${JSON.stringify(id)})`);
    check(choices[0] === 'proposal' && choices.at(-1) === 'other' && choices.length >= 3,
      `${id}: ska ha ett förslag, minst ett alternativ och valet "Något annat".`);
    for (const choice of choices.filter(c => c.startsWith('alt-'))) {
      await run(`__t.pick(${JSON.stringify(id)}, ${JSON.stringify(choice)})`);
      const prompt = await run('__t.prompt()');
      const block = prompt.split('\n\n').find(b => b.startsWith(id + ' ')) || '';
      check(block.includes('alternativet, "'), `${id}: prompten säger inte att alternativet valdes.`);
      check(/\n {3}Berör: \S/.test(block), `${id}: alternativet saknar raden "Berör".`);
      check(!block.includes('undefined'), `${id}: prompten innehåller "undefined", något fält saknas i DATA.`);
    }
    await run(`__t.pick(${JSON.stringify(id)}, 'proposal')`);
    const block = (await run('__t.prompt()')).split('\n\n').find(b => b.startsWith(id + ' ')) || '';
    check(block.includes('specens förslag, "') && !block.includes('Berör:'), `${id}: förslaget ska stå utan raden "Berör".`);
  }
  check(await run('__t.progress()') === `${n} av ${n} beslutade`, 'Räknaren stämmer inte när allt är valt.');
  const full = await run('__t.prompt()');
  check(/^Uppdatera specen docs\/specs\/\d{3}-[a-z0-9-]+\.html /.test(full), 'Promptens första rad pekar inte ut specen.');
  check(!full.includes('Inte beslutade än'), 'Prompten säger att något är öppet fast allt är valt.');
  check(/\n6\. .*-beslut\.html ska raderas/.test(full), 'Prompten ska fråga om beslutssidan ska raderas när allt är beslutat.');
  await shot('beslut-allt-valt', 1400, 1000);

  // "Något annat" räknas först när det finns en kommentar.
  await run(`__t.pick(${JSON.stringify(ids[0])}, 'other')`);
  check((await run('__t.chips()'))[0] === 'Öppen', '"Något annat" utan kommentar ska räknas som öppet.');
  check(await run(`!document.querySelector('.field__hint').hidden`), 'Uppmaningen att skriva en kommentar visas inte.');
  if (n > 1) check((await run('__t.prompt()')).includes('Inte beslutade än: ' + ids[0]), 'Det öppna beslutet nämns inte i prompten.');
  await run(`__t.comment(0, 'Rad ett\\nrad två')`);
  check((await run('__t.chips()'))[0] === 'Beslutad', '"Något annat" med kommentar ska räknas som beslutat.');
  check((await run('__t.prompt()')).includes('   Kommentar: Rad ett rad två'), 'Kommentaren kom inte med i prompten på en rad.');

  // Kopiering, med ett riktigt klick.
  const at = await run(`(() => { const b = document.getElementById('copy'); b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await send('Input.dispatchMouseEvent', { type, x: at.x, y: at.y, button: 'left', clickCount: 1 });
  }
  await sleep(300);
  check((await run(`document.getElementById('status').textContent`)).startsWith('Kopierad'), 'Kopieringen gick inte igenom.');

  // Valen finns kvar efter omladdning.
  const before = await run('__t.prompt()');
  await send('Page.reload');
  await sleep(700);
  check(await run(`document.getElementById('prompt').value`) === before, 'Valen försvann när sidan laddades om.');

  // Ångra och rensa.
  await run(`document.querySelector('.card__foot .button').click()`);
  check(await run(`document.querySelectorAll('.card__head .chip')[0].textContent`) === 'Öppen', '"Ångra valet" fungerar inte.');
  await send('Emulation.setDeviceMetricsOverride', { width: 420, height: 1200, deviceScaleFactor: 1, mobile: false });
  check(await run('document.documentElement.scrollWidth <= window.innerWidth'), 'Sidan går utanför skärmen i sidled på en smal skärm.');
  await shot('beslut-smal', 420, 1200);
  await run(`document.getElementById('reset').click()`);
  check(await run(`document.getElementById('prompt').value`) === '' && await run(`document.querySelectorAll('input:checked').length`) === 0, '"Rensa alla val" fungerar inte.');

  for (const e of exceptions) failures.push('JavaScript-fel på sidan: ' + e);
  ws.close();
} catch (e) {
  failures.push('Provkörningen avbröts: ' + e.message);
} finally {
  chrome.kill();
  await sleep(200);
  rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

if (failures.length) {
  for (const f of failures) console.log('FEL  ' + f);
  console.log(`\n${failures.length} fel.`);
  process.exit(1);
}
console.log('Beslutssidan fungerar.' + (shotsDir ? ' Skärmbilder i ' + shotsDir + '.' : ''));
