// Hjälp för webbläsartesterna: startar Maya och Chromium och styr sidan och Chromiums
// virtuella authenticator över Chrome DevTools Protocol. Inga npm-paket, bara Node 22 eller senare.
//
// Kräver att webbfilerna är byggda med `cargo leptos build`, och Chromium eller Chrome.

import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { createServer as createHttpServer } from 'node:http';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const sleep = ms => new Promise(r => setTimeout(r, ms));

/** Väntar tills `check()` ger ett sant värde. Kastar med `what` efter `ms` millisekunder. */
export async function until(what, check, ms = 10000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    // Ett svar som aldrig kommer får inte hålla kvar testet efter tidsgränsen.
    let timer;
    const left = new Promise((_, fail) => { timer = setTimeout(() => fail(new Error('inget svar')), Math.max(end - Date.now(), 0)); });
    try { last = await Promise.race([check(), left]); if (last) return last; } catch (e) { last = e.message; } finally { clearTimeout(timer); }
    await sleep(100);
  }
  throw new Error(`${what}: väntade i ${ms} ms, senaste svar ${JSON.stringify(last)}`);
}

async function freePort() {
  return new Promise((ok, fail) => {
    const server = createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => ok(port));
    });
    server.on('error', fail);
  });
}

/** Startar Maya med en tom datakatalog på en ledig port. */
export async function startMaya({ env: extra = {} } = {}) {
  const binary = process.env.MAYA_BIN || join(root, 'target/debug/maya');
  if (!existsSync(binary)) throw new Error(`${binary} finns inte. Kör cargo leptos build först.`);
  const port = await freePort();
  const dataDir = mkdtempSync(join(tmpdir(), 'maya-webbtest-'));
  // `extra` är miljövariabler för testet, till exempel MAYA_TODAY i debug-bygget.
  const env = { ...process.env, MAYA_LOG: 'info', ...extra };
  delete env.MAYA_PUBLIC_URL;
  delete env.MAYA_DATA_DIR;
  delete env.MAYA_LISTEN;
  let log = '', child = null;
  const launch = () => {
    child = spawn(binary, ['--data-dir', dataDir, '--listen', `127.0.0.1:${port}`], { env, stdio: ['ignore', 'ignore', 'pipe'] });
    child.stderr.on('data', d => { log += d; });
  };
  const halt = async () => {
    if (!child) return;
    const gone = new Promise(r => child.once('exit', r));
    child.kill('SIGTERM');
    // En server som inte avslutas på SIGTERM får inte hålla kvar testkörningen.
    if (await Promise.race([gone.then(() => true), sleep(5000).then(() => false)]) === false) child.kill('SIGKILL');
    child.stderr.destroy();
    child = null;
  };
  launch();
  // Länken med engångskoden skrivs efter raden "nås på", eftersom datakatalogen är tom.
  // På en CI-runner startar fyra servrar och flera Chromium samtidigt, och starten har tagit
  // över 15 s där. Gränsen är därför 60 s. Startar Maya inte stoppas processen, så att testkörningen inte hänger på den, och felet
  // har slutet av loggen.
  const exited = new Promise(r => child.once('exit', code => r(code)));
  let status = null;
  exited.then(code => { status = code; });
  try {
    await until('Maya startade inte', () => status !== null || (log.includes('nås på http') && log.includes('/skapa-konto#')), 60000);
    if (status !== null) throw new Error(`Maya avslutades med ${status}`);
  } catch (error) {
    await halt();
    throw new Error(`${error.message}. Slutet av loggen:\n${log.split('\n').slice(-30).join('\n')}`);
  }
  const url = `http://localhost:${port}`;
  return {
    port,
    url,
    dataDir,
    log: () => log,
    /** Länken med engångskoden från första start. */
    firstLink: () => log.match(/http:\/\/localhost:\d+\/skapa-konto#[A-Z0-9-]+/)[0],
    /** `maya registration-code`, och länken det skriver ut. */
    registrationCode(email) {
      const args = ['registration-code', '--data-dir', dataDir, '--public-url', url];
      if (email) args.push('--email', email);
      const r = spawnSync(binary, args, { encoding: 'utf8', env });
      if (r.status !== 0) throw new Error(`registration-code: ${r.stderr}`);
      return r.stdout.match(/http:\/\/localhost:\d+\/skapa-konto#[A-Z0-9-]+/)[0];
    },
    /** Kör SQL direkt i databasen. */
    sql(statement) {
      const db = new DatabaseSync(join(dataDir, 'maya.db'));
      try { return db.prepare(statement).all(); } finally { db.close(); }
    },
    /** Stoppar servern men behåller datakatalogen, som när servern stängs av. */
    halt,
    /** Startar servern igen med samma datakatalog och port. */
    async restart() {
      await halt();
      const started = log.split('nås på http').length;
      launch();
      await until('Maya startade inte igen', () => log.split('nås på http').length > started, 60000);
    },
    async stop() {
      await halt();
      rmSync(dataDir, { recursive: true, force: true });
    },
  };
}

function chromium() {
  const has = b => spawnSync('which', [b]).status === 0;
  const found = [process.env.CHROMIUM, 'chromium', 'chromium-browser', 'google-chrome-stable', 'google-chrome'].filter(Boolean).find(has);
  if (!found) throw new Error('Hittade varken Chromium eller Chrome.');
  return found;
}

/**
 * En egen Chromium med egen profil, som ett eget webbläsarfönster. Med `profile` används den
 * katalogen som profil och finns kvar efter `close()`, så att webbläsaren går att starta om.
 */
export async function startBrowser({ width = 1280, height = 800, profile } = {}) {
  const work = mkdtempSync(join(tmpdir(), 'maya-chromium-'));
  const profileDir = profile ?? join(work, 'profil');
  // En kvarlämnad fil från förra starten pekar på en port som inte längre gäller.
  rmSync(join(profileDir, 'DevToolsActivePort'), { force: true });
  const args = ['--headless', '--disable-gpu', '--no-first-run', '--no-default-browser-check',
    '--remote-debugging-port=0', `--user-data-dir=${profileDir}`, 'about:blank'];
  // GitHubs körare tillåter inte Chromiums sandlåda.
  if (process.env.CI) args.unshift('--no-sandbox');
  const chrome = spawn(chromium(), args, { stdio: 'ignore' });
  const portFile = join(profileDir, 'DevToolsActivePort');
  const port = await until('Chromium startade inte', () => existsSync(portFile) && readFileSync(portFile, 'utf8').split('\n')[0].trim(), 60000);
  const targets = await until('Chromium svarar inte', async () => (await fetch(`http://127.0.0.1:${port}/json`)).json());
  const ws = new WebSocket(targets.find(t => t.type === 'page').webSocketDebuggerUrl);
  await new Promise((ok, fail) => { ws.addEventListener('open', ok); ws.addEventListener('error', fail); });

  let nextId = 0;
  const pending = new Map(), listeners = new Set(), errors = [];
  // Bilderna i filmen som spelas in, med tiden de kom.
  let frames = null;
  ws.addEventListener('message', m => {
    const message = JSON.parse(m.data);
    if (pending.has(message.id)) { pending.get(message.id)(message); pending.delete(message.id); }
    if (message.method === 'Runtime.exceptionThrown') errors.push(message.params.exceptionDetails.exception?.description || message.params.exceptionDetails.text);
    if (message.method === 'Page.screencastFrame') {
      send('Page.screencastFrameAck', { sessionId: message.params.sessionId });
      if (frames) {
        const file = join(work, `bild-${String(frames.length).padStart(5, '0')}.png`);
        writeFileSync(file, Buffer.from(message.params.data, 'base64'));
        frames.push({ file, t: Date.now() });
      }
    }
    for (const listener of listeners) listener(message);
  });
  // Ett anrop som Chrome aldrig svarar på blir ett fel i stället för ett test som hänger.
  const send = (method, params = {}) => new Promise((ok, fail) => {
    const id = ++nextId;
    const timer = setTimeout(() => { pending.delete(id); fail(new Error(`${method}: inget svar på 30 s`)); }, 30000);
    pending.set(id, ({ result, error }) => {
      clearTimeout(timer);
      error ? fail(new Error(`${method}: ${error.message}`)) : ok(result);
    });
    ws.send(JSON.stringify({ id, method, params }));
  });
  for (const domain of ['Page', 'Runtime', 'Network', 'WebAuthn']) await send(`${domain}.enable`);
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  await send('Emulation.setFocusEmulationEnabled', { enabled: true });

  const page = {
    send,
    /** Fel som har kastats i sidan sedan starten. */
    errors,
    /** Kör kod i sidan och svarar med värdet. */
    async eval(expression) {
      const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
      return result.value;
    },
    /** Öppnar `url` och väntar tills sidan är hydrerad. */
    async goto(url) {
      // Till samma sida med ett annat # byter webbläsaren bara #, utan att ladda om.
      if (url.includes('#')) await send('Page.navigate', { url: 'about:blank' });
      await send('Page.navigate', { url });
      await page.hydrated();
    },
    /** Väntar tills sidan har laddat och WASM-filen har körts. */
    async hydrated() {
      await until('sidan laddades inte', () => page.eval('document.readyState === "complete"'));
      await until('sidan hydrerades inte', () => page.eval('document.documentElement.hasAttribute("data-hydrated")'));
    },
    /** Slår av eller på JavaScript i sidan. Utan JavaScript hydreras sidorna inte. */
    javascript: on => send('Emulation.setScriptExecutionDisabled', { value: !on }),
    /** Väntar på en ny sida efter en vanlig sidladdning, utan att vänta på hydrering. */
    async waitForLoad(path) {
      await until(`adressen blev inte ${path}`, async () => (await page.eval('location.pathname + location.search')) === path);
      await until('sidan laddades inte', () => page.eval('document.readyState === "complete"'));
    },
    /** Väntar på en ny sida efter en omdirigering eller ett klick. */
    async waitForPath(path) {
      await until(`adressen blev inte ${path}`, async () => (await page.eval('location.pathname + location.search')) === path);
      await page.hydrated();
    },
    path: () => page.eval('location.pathname + location.search'),
    text: selector => page.eval(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? null`),
    /** Klickar mitt på elementet, som en mus. */
    async click(selector) {
      const point = await page.eval(`(() => {
        const e = document.querySelector(${JSON.stringify(selector)});
        if (!e) return null;
        e.scrollIntoView({ block: 'center', behavior: 'instant' });
        const r = e.getBoundingClientRect();
        return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
      })()`);
      if (!point) throw new Error(`Hittar inget element ${selector}.`);
      if (frames) {
        // En ring visar var klicket sker, eftersom muspekaren inte syns i filmen.
        await page.eval(`(() => {
          const d = document.createElement('div');
          d.style.cssText = 'position:fixed;z-index:99999;pointer-events:none;width:44px;height:44px;border:3px solid currentColor;border-radius:50%;left:${point.x - 25}px;top:${point.y - 25}px';
          document.body.append(d); setTimeout(() => d.remove(), 900);
        })()`);
        await sleep(500);
      }
      for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, ...point, button: 'left', clickCount: 1 });
      await sleep(150);
    },
    /** Skriver text i fältet med `selector`. */
    async fill(selector, text) {
      await page.click(selector);
      await send('Input.insertText', { text });
    },
    /** Trycker på Tab, Shift+Tab, Enter, Escape eller Space. */
    async key(name) {
      const shift = name.startsWith('Shift+'), key = shift ? name.slice(6) : name;
      const codes = { Tab: 9, Enter: 13, Escape: 27, Space: 32 };
      const event = { key: key === 'Space' ? ' ' : key, code: key, windowsVirtualKeyCode: codes[key], modifiers: shift ? 8 : 0 };
      await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...event });
      if (key === 'Enter' || key === 'Space') await send('Input.dispatchKeyEvent', { type: 'char', ...event, text: key === 'Enter' ? '\r' : ' ' });
      await send('Input.dispatchKeyEvent', { type: 'keyUp', ...event });
      await sleep(150);
    },
    /** Elementet som har fokus, som `id` eller text. */
    focused: () => page.eval('document.activeElement?.id || document.activeElement?.textContent?.trim() || null'),
    /** Lägger till en virtuell authenticator med passkeys och svarar med dess id. */
    async authenticator(options = {}) {
      const { authenticatorId } = await send('WebAuthn.addVirtualAuthenticator', { options: {
        protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true,
        isUserVerified: true, automaticPresenceSimulation: true, ...options } });
      return authenticatorId;
    },
    removeAuthenticator: authenticatorId => send('WebAuthn.removeVirtualAuthenticator', { authenticatorId }),
    credentials: async authenticatorId => (await send('WebAuthn.getCredentials', { authenticatorId })).credentials,
    addCredential: (authenticatorId, credential) => send('WebAuthn.addCredential', { authenticatorId, credential }),
    setWidth: w => send('Emulation.setDeviceMetricsOverride', { width: w, height, deviceScaleFactor: 1, mobile: false }),
    /** Börjar spela in en film av sidan. */
    async startFilm() {
      frames = [];
      await send('Page.startScreencast', { format: 'png', everyNthFrame: 1 });
      await sleep(300);
    },
    /** Slutar spela in och sparar filmen som WebM med ffmpeg. */
    async stopFilm(out) {
      await sleep(1200);
      const end = Date.now();
      await send('Page.stopScreencast');
      const recorded = frames;
      frames = null;
      if (!recorded?.length) throw new Error('Inga bilder spelades in.');
      // Chromium skickar bara en bild när något ändras, så varje bild visas tills nästa kommer.
      const list = recorded.map((f, i) => `file '${f.file}'\nduration ${Math.max(0.02, ((recorded[i + 1]?.t ?? end) - f.t) / 1000)}`).join('\n');
      writeFileSync(join(work, 'lista.txt'), `${list}\nfile '${recorded.at(-1).file}'\n`);
      const r = spawnSync('ffmpeg', ['-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', join(work, 'lista.txt'),
        '-vf', 'fps=12,scale=trunc(iw/2)*2:trunc(ih/2)*2', '-c:v', 'libvpx-vp9', '-crf', '36', '-b:v', '0', '-pix_fmt', 'yuv420p', out], { encoding: 'utf8' });
      if (r.status !== 0) throw new Error(`ffmpeg: ${r.stderr}`);
      for (const f of recorded) rmSync(f.file, { force: true });
    },
    /** Sparar en skärmdump av det som syns. */
    async screenshot(out) {
      const { data } = await send('Page.captureScreenshot', { format: 'png' });
      writeFileSync(out, Buffer.from(data, 'base64'));
    },
    /** Stänger webbläsaren som en användare gör, så att profilen sparas. */
    async close() {
      const gone = new Promise(r => chrome.once('exit', r));
      try {
        // Varje steg har en tidsgräns, så att en webbläsare som inte svarar inte håller kvar körningen.
        const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`, { signal: AbortSignal.timeout(5000) })).json();
        const browser = new WebSocket(webSocketDebuggerUrl);
        await new Promise((ok, fail) => {
          browser.addEventListener('open', ok);
          browser.addEventListener('error', fail);
          setTimeout(() => fail(new Error('Ingen anslutning till webbläsaren.')), 5000).unref();
        });
        browser.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
      } catch {
        chrome.kill();
      }
      if (await Promise.race([gone.then(() => true), sleep(5000)]) !== true) {
        chrome.kill('SIGKILL');
        await Promise.race([gone, sleep(2000)]);
      }
      rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    },
  };
  return page;
}

const base64url = bytes => Buffer.from(bytes).toString('base64url');

/**
 * En OAuth-klient i testet, som en AI-klient gör det: registrering, PKCE, en callback-server
 * på loopback, tokens och anrop till `/mcp` (krav Q5). Med `redirectUri` används den adressen i
 * stället för callback-servern, till exempel en på https som aldrig nås.
 */
export async function oauthClient(maya, { name = 'Claude Code', redirectUri } = {}) {
  const received = [];
  let wake = null;
  const server = createHttpServer((request, response) => {
    const url = new URL(request.url, 'http://localhost');
    if (url.pathname === '/callback') {
      received.push(Object.fromEntries(url.searchParams));
      wake?.();
    }
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    response.end('<!doctype html><html lang="sv"><title>Klienten</title><p>Klienten har fått svaret.</p></html>');
  });
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const callback = redirectUri ?? `http://localhost:${server.address().port}/callback`;
  const body = { redirect_uris: [callback] };
  if (name) body.client_name = name;
  const registered = await fetch(`${maya.url}/oauth/register`, {
    method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body),
  });
  if (registered.status !== 201) throw new Error(`registreringen gav ${registered.status}`);
  const { client_id: id } = await registered.json();
  const resource = `${maya.url}/mcp`;
  // Scope ur den första utmaningen, som en klient gör (O22 i spec 006).
  const challenge = (await fetch(resource, { method: 'POST' })).headers.get('www-authenticate') ?? '';
  const scope = /scope="([^"]*)"/.exec(challenge)?.[1] ?? 'read';
  let verifier = null, seen = 0;
  const form = fields => new URLSearchParams(fields).toString();
  const formPost = (path, fields) => fetch(`${maya.url}${path}`, {
    method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: form(fields),
  });

  const client = {
    id,
    callback,
    scope,
    state: null,
    /** En ny begäran med PKCE, och adressen till `/oauth/authorize` för den. */
    start() {
      verifier = base64url(randomBytes(32));
      client.state = base64url(randomBytes(12));
      const query = new URLSearchParams({
        response_type: 'code', client_id: id, redirect_uri: callback, state: client.state, scope,
        resource, code_challenge: base64url(createHash('sha256').update(verifier).digest()),
        code_challenge_method: 'S256',
      });
      return `${maya.url}/oauth/authorize?${query}`;
    },
    /** Väntar på nästa svar till callback-adressen och svarar med dess query. */
    async answer(ms = 10000) {
      await until('klienten fick inget svar', () => received.length > seen, ms);
      return received[seen++];
    },
    /** Svaren som har kommit och inte lästs. */
    unread: () => received.length - seen,
    /** Byter koden mot tokens. */
    async exchange(code) {
      const response = await formPost('/oauth/token', {
        grant_type: 'authorization_code', code, code_verifier: verifier, redirect_uri: callback, client_id: id, resource,
      });
      if (response.status !== 200) throw new Error(`utbytet gav ${response.status}: ${await response.text()}`);
      return response.json();
    },
    /** Loggar ut som `claude mcp logout`: återkallar refresh token. */
    revoke: token => formPost('/oauth/revoke', { token, token_type_hint: 'refresh_token', client_id: id }),
    /** Anropar `list_organisations` över `/mcp` och svarar med statuskoden och texten. */
    async listOrganisations(access) {
      const { status, text } = await client.callTool(access, 'list_organisations', {});
      return { status, text };
    },
    /**
     * Anropar ett tool över `/mcp`, som en AI-klient gör, och svarar med statuskoden, texten och
     * structured content.
     */
    async callTool(access, name, args) {
      const headers = {
        authorization: `Bearer ${access}`, 'content-type': 'application/json',
        accept: 'application/json, text/event-stream', 'mcp-protocol-version': '2025-06-18',
      };
      const call = (message, session) => fetch(resource, {
        method: 'POST', headers: session ? { ...headers, 'mcp-session-id': session } : headers, body: JSON.stringify(message),
      });
      const initialized = await call({ jsonrpc: '2.0', id: 1, method: 'initialize', params: {
        protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'klienten i testet', version: '1' } } });
      if (initialized.status !== 200) return { status: initialized.status, text: null };
      const session = initialized.headers.get('mcp-session-id');
      await initialized.text();
      await (await call({ jsonrpc: '2.0', method: 'notifications/initialized' }, session)).text();
      const response = await call({ jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name, arguments: args } }, session);
      const text = await response.text();
      if (response.status !== 200) return { status: response.status, text: null };
      const message = text.split('\n').filter(line => line.startsWith('data:')).map(line => line.slice(5).trim())
        .filter(Boolean).map(data => JSON.parse(data)).find(m => m.id === 2) ?? JSON.parse(text);
      return {
        status: 200,
        text: message.result.content.map(c => c.text).join('\n'),
        structured: message.result.structuredContent ?? null,
        isError: message.result.isError ?? false,
      };
    },
    // Chromium kan hålla en anslutning öppen mot callback-servern, och då väntar server.close()
    // för evigt. Därför stängs alla anslutningar först.
    close: () => new Promise(ok => { server.close(ok); server.closeAllConnections(); }),
  };
  return client;
}
