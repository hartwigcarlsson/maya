// Spec 004: inloggning för MCP med OAuth2, i Chromium.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Kontot skapas med en riktig passkey i Chromiums virtuella authenticator. Acceptanstesten 4,
// 6–13 och 15–19 körs i ordning mot samma server med en klient i testet (oauthClient i cdp.mjs),
// som genomgången i specen. 1, 2, 3, 5 och 14 finns i crates/maya-server/tests/oauth.rs.

import assert from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, test as nodeTest } from 'node:test';

import { oauthClient, startBrowser, startMaya, until } from './cdp.mjs';

let maya, browser, device;
// Det andra kontot, Bo Berg, i ett eget fönster.
let other, deviceBo;
// Klienten som står för Claude Code, och de andra klienterna i testerna.
let claude;
const clients = [];

before(async () => {
  maya = await startMaya();
  browser = await startBrowser();
  device = await browser.authenticator();
  await browser.goto(maya.firstLink());
  await until('formuläret för nytt konto visas inte', () => browser.eval('!!document.querySelector("#name")'));
  await browser.fill('#name', 'Anna Andersson');
  await browser.fill('#email', 'anna@example.se');
  await browser.click('#register');
  await browser.waitForPath('/konto');
  other = await startBrowser();
  deviceBo = await other.authenticator();
});

// Varje steg i städningen får högst tio sekunder, så att servern alltid stoppas och körningen
// inte hänger tills CI avbryter den, även om något steg inte blir klart.
async function within(what, step) {
  let timer;
  const limit = new Promise(r => { timer = setTimeout(() => r(console.error(`${what} blev inte klart på 10 s.`)), 10000); });
  try { await Promise.race([step().catch(e => console.error(`${what}: ${e.message}`)), limit]); } finally { clearTimeout(timer); }
}

after(async () => {
  for (const client of clients) await within('En klient stängdes', () => client.close());
  await within('Det andra fönstret stängdes', async () => other?.close());
  await within('Webbläsaren stängdes', async () => browser?.close());
  await within('Maya stoppades', async () => maya?.stop());
});

// Med FILM_DIR satt spelar varje acceptanstest in en film, eller tar en skärmdump, av fönstret
// som testet använder, som bevis i planen. Utan den körs testerna som vanligt.
const filmDir = process.env.FILM_DIR;
const SCREENSHOTS = new Set(['A4', 'A6', 'A15', 'A16']);
const pageFor = { A7: () => other, A8: () => other, A9: () => other };

function test(name, fn) {
  const id = name.split(':')[0];
  return nodeTest(name, async () => {
    if (!filmDir || !/^A\d/.test(id)) return fn();
    const page = (pageFor[id] ?? (() => browser))();
    const file = join(filmDir, id.toLowerCase());
    if (SCREENSHOTS.has(id)) {
      try { await fn(); } finally { await page.screenshot(`${file}.png`); }
      return;
    }
    await page.startFilm();
    try { await fn(); } finally { await page.stopFilm(`${file}.webm`); }
  });
}

async function logOut() {
  await browser.click('.app-nav__logout button');
  await browser.waitForPath('/logga-in?utloggad');
}

/** Loggar in på `/logga-in?<query>` och väntar tills adressen är en annan än `/logga-in`. */
async function logInAt(query) {
  await browser.goto(`${maya.url}/logga-in?${query}`);
  await browser.click('button[type=submit]');
  return until('inloggningen blev inte klar', async () => {
    const path = await browser.path();
    return path.startsWith('/logga-in') ? null : path;
  });
}

// Ingressen på sidan "Ge tillgång" när klienten ber om `read propose` (W82 i spec 006).
const LEAD_PROPOSE = 'Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan också föreslå ändringar, som du godkänner eller avvisar i Maya. I den här versionen gäller det kontoplanen och leverantörerna. Det kan inte själv ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder.';

test('R7: next behåller hela queryn tecken för tecken genom inloggningen', async () => {
  // Värden som själva är kodade: +, &, # och ett kodat %, och en redirect_uri med egen query.
  const target = '/konto?state=a%2Bb%26c%23d%2525'
    + '&redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcb%3Fx%3D1%26y%3D2'
    + `&pad=${'x'.repeat(1500)}`;
  await logOut();

  const landed = await logInAt(`next=${encodeURIComponent(target)}`);

  assert.equal(landed, target);
  console.log(`next: ${target.length} tecken, tillbaka på samma adress: ${landed === target}`);
  console.log(`state och redirect_uri efter inloggningen: ${landed.slice(0, 110)}`);
});

/** Kör `navigator.credentials.get` med `ids` som allowCredentials och svarar med utfallet och tiden. */
function getWith(ids) {
  return browser.eval(`(async () => {
    const bytes = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
    const start = performance.now();
    try {
      await navigator.credentials.get({ publicKey: {
        challenge: crypto.getRandomValues(new Uint8Array(32)),
        rpId: 'localhost',
        userVerification: 'required',
        allowCredentials: ${JSON.stringify(ids)}.map(id => ({ type: 'public-key', id: bytes(id) })),
        timeout: 60000,
      } });
      return { result: 'svar', ms: Math.round(performance.now() - start) };
    } catch (e) {
      return { result: e.name, ms: Math.round(performance.now() - start) };
    }
  })()`);
}

test('R8: allowCredentials i Chromium med den virtuella authenticatorn', async () => {
  await browser.goto(`${maya.url}/konto`);
  const [credential] = await browser.credentials(device);
  // Ett id som authenticatorn inte har, lika långt som det riktiga.
  const other = Buffer.alloc(Buffer.from(credential.credentialId, 'base64').length, 7).toString('base64');

  const listed = await getWith([credential.credentialId]);
  const unlisted = await getWith([other]);

  console.log(`Med authenticatorns credential i listan: ${listed.result} efter ${listed.ms} ms`);
  console.log(`Utan den i listan: ${unlisted.result} efter ${unlisted.ms} ms`);
  assert.equal(listed.result, 'svar');
  assert.equal(unlisted.result, 'NotAllowedError');
});

// Acceptanstesten i avsnitt 8 i specen.

// Namnet som Claude Code registrerar sig med efter `claude mcp add … maya …`.
const CLAUDE_CODE = 'Claude Code (maya)';
const PRIMARY = '.app-grant__buttons .m-button--primary';
const CANCEL = '.app-grant__cancel button';
const SWITCH = '.app-grant__switch button';
const NOTICE = '.m-notice:not([role=note])';
const NO_JS = 'Passkeys kräver JavaScript. Slå på JavaScript för den här sidan och ladda om.';
const FOR_PROGRAM = 'Ett program vill ansluta till Maya. Logga in för att se vilket och välja om det ska få tillgång.';
const pathOf = url => { const u = new URL(url); return u.pathname + u.search; };
const grants = () => maya.sql('SELECT count(*) AS n FROM oauth_grant')[0].n;
const fits = page => page.eval('document.documentElement.scrollWidth <= innerWidth');
const values = page => page.eval('[...document.querySelectorAll(".app-auth__user > div")].map(d => [d.querySelector("dt").innerText, [...d.querySelectorAll("dd")].map(e => e.innerText.trim())])');
const clientRows = page => page.eval('[...document.querySelectorAll("section[aria-labelledby=ai-clients-heading] tbody tr")].map(r => [...r.querySelectorAll("th .m-table__title, th .m-table__note, td")].map(c => c.innerText.trim()))');

async function registerCompany(page, number, name) {
  await page.goto(`${maya.url}/foretag/nytt`);
  await page.fill('#organisationsnummer', number);
  await page.fill('#namn', name);
  await page.click('.app-org-form button[type=submit]');
  await until('företagets sida visas inte', async () => /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(await page.path()));
}

/** Öppnar sidan "Ge tillgång" för en ny begäran från `client`. */
async function grantPage(page, client) {
  const url = client.start();
  await page.goto(url);
  assert.equal(await page.path(), pathOf(url));
  return url;
}

/** Ger tillgång med passkeyn och byter koden mot tokens, som klienten gör. */
async function giveAccess(page, client) {
  await page.click(PRIMARY);
  const answer = await client.answer();
  assert.equal(answer.state, client.state);
  assert.ok(answer.code, JSON.stringify(answer));
  return client.exchange(answer.code);
}

/** Byter passkeyn i fönstrets authenticator mot `credential` och svarar med den nya authenticatorn. */
async function swapCredential(page, authenticatorId, credential, options) {
  await page.removeAuthenticator(authenticatorId);
  const id = await page.authenticator(options);
  if (credential) await page.addCredential(id, credential);
  return id;
}

/**
 * Trycker Tab tills elementet med `target` som id eller text har fokus, eller tills `target`
 * svarar sant för det, och svarar med vägen dit.
 */
async function tabTo(page, target) {
  const reached = typeof target === 'function' ? target : focused => focused === target;
  const visited = [];
  for (let i = 0; i < 30; i++) {
    await page.key('Tab');
    // Efter en sidladdning kan första Tab hamna på sidan själv.
    if (await page.eval('document.activeElement === document.body')) continue;
    const focused = await page.focused();
    visited.push(focused);
    assert.equal(await page.eval('document.activeElement.matches(":focus-visible")'), true, `fokusringen på ${focused}`);
    if (reached(focused)) return visited;
  }
  throw new Error(`Tab når inte ${target}: ${visited.join(', ')}`);
}

test('A4: sidan "Ge tillgång" för Claude Code (maya)', async () => {
  await registerCompany(browser, '5566778899', 'Exempelbolaget AB');
  claude = await oauthClient(maya, { name: CLAUDE_CODE });
  clients.push(claude);
  await grantPage(browser, claude);

  assert.equal(await browser.eval('document.title'), 'Ge tillgång – Maya');
  assert.equal(await browser.text('h1'), 'Ge Claude Code (maya) tillgång till Maya?');
  assert.deepEqual(await values(browser), [
    ['Inloggad som', ['Anna Andersson\nanna@example.se\nByt konto']],
    ['Program', [CLAUDE_CODE, 'Namnet anges av programmet självt.']],
    ['Svaret skickas till', ['Den här datorn (localhost)']],
  ]);
  assert.equal(await browser.text('.m-notice[role=note]'), 'Programmet körs på den här datorn. Ge bara tillgång om du själv just bad det ansluta till Maya.');
  // Klienten bad om scope ur svaret 401 (O22 och W82 i spec 006).
  assert.equal(claude.scope, 'read propose');
  assert.equal(await browser.text('.app-auth__lead'), LEAD_PROPOSE);
  assert.equal(await browser.eval('document.querySelector(".m-nav__links")'), null, 'toppmenyn har bara ordmärket');
  assert.equal(await browser.eval('document.activeElement.tagName'), 'BODY');
});

test('A6: /konto efter inloggningen', async () => {
  const tokens = await giveAccess(browser, claude);
  claude.tokens = tokens;
  const listed = await claude.listOrganisations(tokens.access_token);
  assert.equal(listed.status, 200);
  assert.match(listed.text, /Exempelbolaget AB \(556677-8899\)/);

  await browser.goto(`${maya.url}/konto`);
  const [row, ...rest] = await clientRows(browser);
  assert.equal(rest.length, 0);
  assert.equal(row[0], CLAUDE_CODE);
  assert.match(row[1], /^Kan läsa och föreslå ändringar\. Fick tillgång med passkeyn .+\.$/);
  assert.match(row[2], /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/, 'Tillgång sedan');
  assert.match(row[3], /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/, 'Senast använd');
});

test('A7: ett andra konto', async () => {
  // Som `claude mcp logout`.
  assert.equal((await claude.revoke(claude.tokens.refresh_token)).status, 200);
  assert.deepEqual(maya.sql('SELECT end_reason FROM oauth_grant').map(row => row.end_reason), ['client_logout']);

  await other.goto(maya.registrationCode());
  await until('formuläret för nytt konto visas inte', () => other.eval('!!document.querySelector("#name")'));
  await other.fill('#name', 'Bo Berg');
  await other.fill('#email', 'bo@example.se');
  await other.click('#register');
  await other.waitForPath('/konto');
  await registerCompany(other, '5560001116', 'Bobolaget AB');

  await grantPage(other, claude);
  assert.deepEqual((await values(other))[0], ['Inloggad som', ['Bo Berg\nbo@example.se\nByt konto']]);
  const tokens = await giveAccess(other, claude);
  const listed = await claude.listOrganisations(tokens.access_token);
  assert.match(listed.text, /Bobolaget AB/);
  assert.doesNotMatch(listed.text, /Exempelbolaget/);

  await browser.goto(`${maya.url}/konto`);
  assert.deepEqual(await clientRows(browser), []);
  assert.equal(await browser.text('section[aria-labelledby=ai-clients-heading] .app-card-body'), 'Inga AI-klienter har tillgång.');
});

test('A8: inloggning först', async () => {
  await other.goto(`${maya.url}/konto`);
  await other.click('.app-nav__logout button');
  await other.waitForPath('/logga-in?utloggad');
  const url = claude.start();
  await other.goto(url);
  assert.equal(await other.path(), `/logga-in?next=${encodeURIComponent(pathOf(url))}`);
  assert.equal(await other.text(NOTICE), FOR_PROGRAM);

  await other.click('button[type=submit]');
  await other.waitForPath(pathOf(url));
  assert.equal(await other.text('h1'), 'Ge Claude Code (maya) tillgång till Maya?');
});

test('A9: "Avbryt"', async () => {
  const before = grants();
  await other.click(CANCEL);
  const answer = await claude.answer();
  assert.deepEqual(answer, { error: 'access_denied', state: claude.state, iss: maya.url });
  assert.equal(grants(), before);
  await other.goto(`${maya.url}/konto`);
  assert.deepEqual((await clientRows(other)).map(r => r[0]), [CLAUDE_CODE], 'bara raden från A7');
});

test('A10: koppla från', async () => {
  await grantPage(browser, claude);
  const tokens = await giveAccess(browser, claude);
  assert.equal((await claude.listOrganisations(tokens.access_token)).status, 200);

  await browser.goto(`${maya.url}/konto`);
  await browser.click('button[aria-label="Koppla från Claude Code (maya)"]');
  await until('dialogen öppnas inte med fokus på Avbryt', async () => (await browser.focused()) === 'disconnect-cancel');
  assert.equal(await browser.text('#disconnect-heading'), 'Koppla från Claude Code (maya)?');
  assert.equal(await browser.text('.app-dialog__text'), 'Programmet kan inte längre läsa eller föreslå något i Maya. Förslag som det har lämnat ligger kvar tills du godkänner eller avvisar dem.');
  await browser.click('.m-overlay .m-button--primary');
  await until('beskedet visas inte', async () => (await browser.text('.m-notice')) === 'Claude Code (maya) är frånkopplat.');
  await until('fokus står inte på kortets rubrik', async () => (await browser.focused()) === 'ai-clients-heading');
  assert.deepEqual(await clientRows(browser), []);
  assert.equal((await claude.listOrganisations(tokens.access_token)).status, 401);
});

test('A11: utan JavaScript', async () => {
  await browser.javascript(false);
  try {
    const url = claude.start();
    await browser.send('Page.navigate', { url });
    await browser.waitForLoad(pathOf(url));
    assert.equal(await browser.text('.m-notice[role=status]'), NO_JS);
    assert.equal(await browser.eval(`document.querySelector(${JSON.stringify(PRIMARY)}).disabled`), true);
    const before = grants();
    await browser.click(CANCEL);
    const answer = await claude.answer();
    assert.equal(answer.error, 'access_denied');
    assert.equal(await browser.eval('location.href'), `${claude.callback}?${new URLSearchParams(answer)}`);
    assert.equal(grants(), before);
  } finally {
    await browser.javascript(true);
  }
});

test('A12: bara tangentbordet på 320 px', async () => {
  await browser.setWidth(320);
  try {
    await grantPage(browser, claude);
    assert.equal(await fits(browser), true);
    assert.equal(await browser.eval('document.activeElement === document.body'), true, 'ingen knapp har fokus');
    // Väntläget syns bara om servern dröjer, eftersom den virtuella authenticatorn svarar direkt.
    await browser.eval(`(() => { const f = window.fetch; window.fetch = (u, o) => String(u?.url ?? u).includes('/api/oauth/start') ? new Promise(r => setTimeout(r, 1000)).then(() => f(u, o)) : f(u, o); })()`);
    const visited = await tabTo(browser, 'Ge tillgång med passkey');
    assert.ok(visited.includes('Byt konto'), visited.join(', '));
    await browser.key('Enter');
    await until('knappen säger inte "Väntar på passkey …"', async () => (await browser.text(PRIMARY))?.includes('Väntar på passkey …'));
    const answer = await claude.answer();
    assert.ok(answer.code);
    await claude.exchange(answer.code);

    await browser.goto(`${maya.url}/konto`);
    assert.equal(await fits(browser), true);
    await tabTo(browser, focused => focused.startsWith('disconnect-'));
    assert.equal(await browser.eval('document.activeElement.getAttribute("aria-label")'), 'Koppla från Claude Code (maya)');
  } finally {
    await browser.setWidth(1280);
  }
});

test('A13: en andra passkey tas bort', async () => {
  const [credential] = await browser.credentials(device);
  const second = await swapCredential(browser, device, null);
  await browser.goto(`${maya.url}/konto`);
  await browser.click('#add-passkey');
  await until('den andra passkeyn läggs inte till', async () => (await browser.eval('document.querySelectorAll(".app-passkey-name").length')) === 2);
  const name = await browser.eval('document.querySelectorAll(".app-passkey-name")[1].innerText.trim()');

  await grantPage(browser, claude);
  const tokens = await giveAccess(browser, claude);
  await browser.goto(`${maya.url}/konto`);
  const [row] = await clientRows(browser);
  assert.equal(row[1], `Kan läsa och föreslå ändringar. Fick tillgång med passkeyn ${name}.`);

  await browser.click(`button[aria-label="Ta bort passkeyn ${name}"]`);
  assert.match(await browser.text('.app-dialog__text'), /AI-klienter som fick tillgång med den kopplas från/);
  await browser.click('.m-overlay .m-button--primary');
  await until('beskedet visas inte', async () => (await browser.text('.m-notice')) === `Passkeyn ${name} är borttagen. 1 AI-klient kopplades från.`);
  assert.deepEqual(await clientRows(browser), []);
  assert.equal((await claude.listOrganisations(tokens.access_token)).status, 401);

  device = await swapCredential(browser, second, credential);
});

const LONG = 'Bokföringsassistenten för små och medelstora företag i hela Norden – version 3 med ett mycket långtn';

test('A15: ett namn på 100 tecken', async () => {
  assert.equal([...LONG].length, 100);
  const client = await oauthClient(maya, { name: LONG });
  clients.push(client);
  // Bredden står kvar till A16, så att skärmdumpen visar /konto i 320 px.
  await browser.setWidth(320);
  await grantPage(browser, client);
  assert.equal(await browser.text('h1'), 'Ge ett program tillgång till Maya?');
  assert.deepEqual((await values(browser))[1], ['Program', [LONG, 'Namnet anges av programmet självt.']]);
  assert.equal(await fits(browser), true);
  await giveAccess(browser, client);
  await browser.goto(`${maya.url}/konto`);
  assert.equal((await clientRows(browser))[0][0], LONG);
  assert.equal(await fits(browser), true);
  await browser.eval('document.querySelector("#ai-clients-heading").scrollIntoView()');
});

test('A16: en klient på https', async () => {
  await browser.setWidth(1280);
  const client = await oauthClient(maya, { name: 'Assistenten', redirectUri: 'https://assistent.example.com/callback' });
  clients.push(client);
  await grantPage(browser, client);
  assert.deepEqual((await values(browser))[2], ['Svaret skickas till', ['assistent.example.com']]);
  assert.equal(await browser.text('.m-notice[role=note]'), 'Programmet tar emot svaret på assistent.example.com. Ge bara tillgång om du känner igen adressen och själv just bad programmet ansluta till Maya.');
});

// Authenticatorn med Bo Bergs passkey i det första fönstret, och Annas passkey med nyckeln,
// från A17.
let bosDevice, annasCredential;

test('A17: "Byt konto"', async () => {
  const url = await grantPage(browser, claude);
  await browser.click(SWITCH);
  await browser.waitForPath(`/logga-in?next=${encodeURIComponent(pathOf(url))}`);
  assert.equal(await browser.text(NOTICE), FOR_PROGRAM);

  const [bo] = await other.credentials(deviceBo);
  [annasCredential] = await browser.credentials(device);
  bosDevice = await swapCredential(browser, device, bo);
  await browser.click('button[type=submit]');
  await browser.waitForPath(pathOf(url));
  assert.deepEqual((await values(browser))[0], ['Inloggad som', ['Bo Berg\nbo@example.se\nByt konto']]);
});

test('A18: sessionen försvinner under godkännandet', async () => {
  const path = await browser.path();
  maya.sql('DELETE FROM session');
  await browser.click(PRIMARY);
  await browser.waitForPath(`/logga-in?next=${encodeURIComponent(path)}`);
  const notices = await browser.eval('[...document.querySelectorAll(".m-notice")].map(n => n.innerText)');
  assert.deepEqual(notices, [FOR_PROGRAM, 'Du har loggats ut. Logga in igen för att fortsätta.']);
  await browser.click('button[type=submit]');
  await browser.waitForPath(path);
  assert.equal(await browser.text('h1'), 'Ge Claude Code (maya) tillgång till Maya?');
});

test('A19: avbruten dialog och en annan användares passkey', async () => {
  const before = grants();
  const [bo] = await browser.credentials(bosDevice);
  const refusing = await swapCredential(browser, bosDevice, bo, { isUserVerified: false });
  await browser.click(PRIMARY);
  await until('beskedet om avbruten dialog visas inte', async () => (await browser.text(NOTICE)) === 'Ingen tillgång gavs. Inget har ändrats – försök igen när du vill.');

  // En riktig webbläsare erbjuder inte en annan användares passkey. Utan allowCredentials
  // svarar authenticatorn med Annas, och servern avvisar den (beslutet om punkt 19).
  await swapCredential(browser, refusing, annasCredential);
  await browser.eval(`(() => { const get = navigator.credentials.get.bind(navigator.credentials); navigator.credentials.get = options => { delete options.publicKey.allowCredentials; return get(options); }; })()`);
  await browser.click(PRIMARY);
  await until('beskedet om en annan användares passkey visas inte', async () => (await browser.text(NOTICE)) === 'Passkeyn hör inte till kontot bo@example.se. Välj en passkey för kontot under Inloggad som, eller byt konto.');
  assert.equal(await browser.eval('document.querySelector(".m-notice--danger") !== null'), true);
  assert.equal(grants(), before);
  assert.equal(await browser.eval(`document.querySelector(${JSON.stringify(PRIMARY)}).disabled`), false);
  assert.equal(await browser.eval(`document.querySelector(${JSON.stringify(CANCEL)}).disabled`), false);
});

test('inga fel i sidornas konsol', () => {
  assert.deepEqual(browser.errors, []);
  assert.deepEqual(other.errors, []);
});
