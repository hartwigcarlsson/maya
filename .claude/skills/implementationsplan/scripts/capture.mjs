#!/usr/bin/env node
// Tar en skärmdump eller spelar in en film av en webbsida, som bevis i en plan.
//
//   node capture.mjs URL --out bild.png  [--width 1280] [--height 800] [--full] [--no-js] [STEG ...]
//   node capture.mjs URL --out film.webm [--width 1280] [--height 800] [STEG ...]
//
// Steg utförs i ordning. I en film syns allt, i en skärmdump bara läget efter sista steget:
//   click:CSS-SELEKTOR   markerar elementet och klickar på det
//   wait:MILLISEKUNDER   väntar
//   js:KOD               kör kod i sidan och skriver ut svaret, för det som inte syns i bild
//   sh:KOMMANDO          kör ett kommando, till exempel för att stoppa servern
//   reload               laddar om sidan
//   cdp:METOD JSON       skickar ett kommando över Chrome DevTools Protocol och skriver ut svaret,
//                        till exempel 'cdp:WebAuthn.enable {}'. Fälten i svaret går att använda i
//                        senare steg som ${namn}, till exempel ${authenticatorId}
//   key:TANGENT          trycker på en tangent: Tab, Shift+Tab, Enter, Escape eller Space
//   type:TEXT            skriver texten i fältet som har fokus
//
// Skriver svar från js, fel i konsolen och nätverksanrop till stdout, så att de kan
// läggas i planen som utdata bredvid bilden. Felkod 1 om ett steg misslyckas.
// Kräver Node 22 eller senare och Chromium eller Chrome, och ffmpeg för film.

import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const argv = process.argv.slice(2), opt = { width: 1280, height: 800 }, rest = [];
while (argv.length) {
  const a = argv.shift();
  if (a === '--full' || a === '--no-js') opt[a.slice(2)] = true;
  else if (['--out', '--width', '--height'].includes(a)) opt[a.slice(2)] = argv.shift();
  else rest.push(a);
}
const [url, ...steps] = rest;
const film = /\.webm$/.test(opt.out || '');
if (!url || !/\.(png|webm)$/.test(opt.out || '')) { console.error('Användning: node capture.mjs URL --out bild.png|film.webm [STEG ...]'); process.exit(1); }
const unknown = steps.find(s => !/^((click|wait|js|sh|cdp|key|type):.|reload$)/.test(s));
if (unknown) { console.error(`Okänt steg: ${unknown}`); process.exit(1); }
const width = Number(opt.width), height = Number(opt.height);

const has = b => spawnSync('which', [b]).status === 0;
const browser = ['chromium', 'chromium-browser', 'google-chrome-stable', 'google-chrome'].find(has);
if (!browser) { console.error('Hittade varken Chromium eller Chrome.'); process.exit(2); }
if (film && !has('ffmpeg')) { console.error('ffmpeg saknas. Ta skärmdumpar före och efter i stället.'); process.exit(2); }

const sleep = ms => new Promise(r => setTimeout(r, ms));
const work = mkdtempSync(join(tmpdir(), 'maya-bild-'));
const chrome = spawn(browser, ['--headless', '--disable-gpu', '--hide-scrollbars', '--no-first-run',
  '--remote-debugging-port=0', `--user-data-dir=${join(work, 'profil')}`, 'about:blank'], { stdio: 'ignore' });

try {
  let port = null;
  for (let i = 0; i < 80 && !port; i++) {
    const file = join(work, 'profil', 'DevToolsActivePort');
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
  const vars = {};
  const pending = new Map(), frames = [];
  const send = (method, params = {}) => new Promise(r => { pending.set(++nextId, r); ws.send(JSON.stringify({ id: nextId, method, params })); });
  ws.addEventListener('message', m => {
    const { id, method, params, result, error } = JSON.parse(m.data);
    if (pending.has(id)) { pending.get(id)({ result, error }); pending.delete(id); }
    if (method === 'Page.screencastFrame') {
      const file = join(work, `${String(frames.length).padStart(5, '0')}.png`);
      writeFileSync(file, Buffer.from(params.data, 'base64'));
      frames.push({ file, t: Date.now() });
      send('Page.screencastFrameAck', { sessionId: params.sessionId });
    }
    if (method === 'Network.responseReceived' && !params.response.url.startsWith('data:')) console.log(`anrop    ${params.response.status} ${params.response.url.slice(0, 200)}`);
    if (method === 'Network.loadingFailed') console.log(`anrop    misslyckades: ${params.errorText}`);
    if (method === 'Runtime.exceptionThrown') console.log(`konsol   ${params.exceptionDetails.exception?.description || params.exceptionDetails.text}`);
    if (method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(params.type)) console.log(`konsol   ${params.args.map(a => a.value ?? a.description).join(' ')}`);
  });
  const run = async expression => {
    const { result } = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
    return result.result.value;
  };

  for (const d of ['Page', 'Runtime', 'Network']) await send(`${d}.enable`);
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });
  if (opt['no-js']) await send('Emulation.setScriptExecutionDisabled', { value: true });
  const nav = await send('Page.navigate', { url });
  if (nav.result?.errorText) console.log(`sidan    ${nav.result.errorText}`);
  await sleep(1200);
  if (film) { await send('Page.startScreencast', { format: 'png', everyNthFrame: 1 }); await sleep(1000); }

  for (const step of steps) {
    const at = step.indexOf(':'), kind = at === -1 ? step : step.slice(0, at), value = step.slice(at + 1);
    console.log(`steg     ${step}`);
    if (kind === 'wait') await sleep(Number(value));
    if (kind === 'reload') { await send('Page.reload'); await sleep(1200); }
    if (kind === 'js') console.log(`svar     ${JSON.stringify(await run(value))}`);
    if (kind === 'sh') {
      const r = spawnSync('sh', ['-c', value], { encoding: 'utf8', timeout: 60000 });
      if (r.stdout || r.stderr) console.log((r.stdout + r.stderr).trim());
      if (r.status !== 0) throw new Error(`Kommandot gav felkod ${r.status}.`);
    }
    if (kind === 'cdp') {
      const filled = value.replace(/\$\{(\w+)\}/g, (_, name) => vars[name] ?? '');
      const space = filled.indexOf(' ');
      const method = space === -1 ? filled : filled.slice(0, space);
      const { result, error } = await send(method, space === -1 ? {} : JSON.parse(filled.slice(space + 1)));
      if (error) throw new Error(`${method}: ${error.message}`);
      Object.assign(vars, result);
      console.log(`svar     ${JSON.stringify(result)}`);
    }
    if (kind === 'key') {
      const shift = value.startsWith('Shift+'), key = shift ? value.slice(6) : value;
      const codes = { Tab: 9, Enter: 13, Escape: 27, Space: 32 };
      if (!codes[key]) throw new Error(`Okänd tangent: ${value}`);
      const event = { key: key === 'Space' ? ' ' : key, code: key, windowsVirtualKeyCode: codes[key], modifiers: shift ? 8 : 0 };
      await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...event });
      if (key === 'Enter' || key === 'Space') await send('Input.dispatchKeyEvent', { type: 'char', ...event, text: key === 'Enter' ? '\r' : ' ' });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
      await sleep(film ? 500 : 150);
    }
    if (kind === 'type') { await send('Input.insertText', { text: value }); await sleep(150); }
    if (kind === 'click') {
      const point = await run(`(() => {
        const e = document.querySelector(${JSON.stringify(value)});
        if (!e) return null;
        e.scrollIntoView({ block: 'center', behavior: 'instant' });
        const r = e.getBoundingClientRect();
        return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
      })()`);
      if (!point) throw new Error(`Hittar inget element ${value}.`);
      if (film) {
        // En ring visar var klicket sker, eftersom muspekaren inte syns i filmen.
        await run(`(() => {
          const d = document.createElement('div');
          d.style.cssText = 'position:fixed;z-index:99999;pointer-events:none;width:44px;height:44px;border:3px solid currentColor;border-radius:50%;left:${point.x - 25}px;top:${point.y - 25}px';
          document.body.append(d); setTimeout(() => d.remove(), 900);
        })()`);
        await sleep(600);
      }
      for (const type of ['mousePressed', 'mouseReleased'])
        await send('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 });
      await sleep(500);
    }
  }

  if (film) {
    await sleep(1500);
    const end = Date.now();
    await send('Page.stopScreencast');
    if (!frames.length) throw new Error('Inga bilder spelades in.');
    // Chromium skickar bara en bild när något ändras, så varje bild visas tills nästa kommer.
    const list = frames.map((f, i) => `file '${f.file}'\nduration ${Math.max(0.02, ((frames[i + 1]?.t ?? end) - f.t) / 1000)}`).join('\n');
    writeFileSync(join(work, 'lista.txt'), `${list}\nfile '${frames.at(-1).file}'\n`);
    const r = spawnSync('ffmpeg', ['-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', join(work, 'lista.txt'),
      '-vf', 'fps=12,scale=trunc(iw/2)*2:trunc(ih/2)*2', '-c:v', 'libvpx-vp9', '-crf', '36', '-b:v', '0', '-pix_fmt', 'yuv420p', opt.out], { encoding: 'utf8' });
    if (r.status !== 0) throw new Error(`ffmpeg: ${r.stderr}`);
  } else {
    const shot = { format: 'png' };
    if (opt.full) {
      const { result } = await send('Page.getLayoutMetrics');
      Object.assign(shot, { captureBeyondViewport: true, clip: { x: 0, y: 0, width, height: Math.ceil(result.cssContentSize.height), scale: 1 } });
    }
    const { result, error } = await send('Page.captureScreenshot', shot);
    if (error) throw new Error(error.message);
    writeFileSync(opt.out, Buffer.from(result.data, 'base64'));
  }
  console.log(`sparad   ${opt.out}, ${Math.ceil(statSync(opt.out).size / 1024)} kB`);
} catch (e) {
  console.error('FEL      ' + e.message);
  process.exitCode = 1;
} finally {
  const gone = new Promise(r => chrome.once('exit', r));
  chrome.kill();
  await Promise.race([gone, sleep(3000)]);
  rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
process.exit();
