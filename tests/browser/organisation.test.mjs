// Acceptanstesten 1–12 i spec 003, registrera företag, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra. Punkt 13 syns bara i serverns felkod och logg och finns i
// crates/maya-server/tests/organisation.rs.

import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { after, before, test as nodeTest } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

// Det första fönstret och ett privat fönster för den andra användaren.
let maya, first, second;
// Exempelbolaget AB från punkt 4.
let exempelId;

before(async () => {
  maya = await startMaya();
  [first, second] = await Promise.all([startBrowser(), startBrowser()]);
});

after(async () => {
  for (const browser of [first, second]) await browser?.close();
  await maya?.stop();
});

// Med FILM_DIR satt spelar varje test in en film eller tar en skärmdump av fönstret som testet
// använder, som bevis i planen. Utan den körs testerna som vanligt.
const filmDir = process.env.FILM_DIR;
const SCREENSHOTS = new Set(['A3', 'A6', 'A9', 'A12']);
const pageFor = { A7: () => second };

function test(name, fn) {
  const id = name.split(':')[0];
  return nodeTest(name, async () => {
    if (!filmDir) return fn();
    const page = (pageFor[id] ?? (() => first))();
    const file = join(filmDir, id.toLowerCase());
    if (SCREENSHOTS.has(id)) {
      try { await fn(); } finally { await page.screenshot(`${file}.png`); }
      return;
    }
    // En film har samma bredd hela vägen, även efter ett test i 320 px.
    await page.setWidth(1280);
    await page.startFilm();
    try { await fn(); } finally { await page.stopFilm(`${file}.webm`); }
  });
}

const NUMBER = '#organisationsnummer', NAME = '#namn';
const SUBMIT = '.app-org-form button[type=submit]';
const MISSING_NUMBER = 'Skriv organisationsnumret.';
const MISSING_NAME = 'Skriv företagets namn.';
const CHECK_DIGIT = 'Organisationsnumret stämmer inte. Kontrollera siffrorna, någon är fel eller har bytt plats.';
const PERSONNUMMER = 'Numret ser ut som ett personnummer. Enskild firma går inte att registrera i Maya än.';
const TAKEN = 'Organisationsnumret är redan registrerat i Maya.';
const UNREACHABLE = 'Det gick inte att nå servern. Kontrollera att Maya är igång och försök igen.';

/** Felen under fälten, i ordning. */
const errors = page => page.eval('[...document.querySelectorAll(".m-field__error")].map(e => e.textContent)');
const value = (page, selector) => page.eval(`document.querySelector(${JSON.stringify(selector)}).value`);
const heading = page => page.text('h1');
/** Sidan rullar inte i sidled. */
const fits = page => page.eval('document.documentElement.scrollWidth <= innerWidth');

/** Skapar ett konto med länken och en ny passkey, som en användare gör. */
async function createAccount(page, link, name, email) {
  await page.authenticator();
  await page.goto(link);
  await until('formuläret för nytt konto visas inte', () => page.eval('!!document.querySelector("#name")'));
  await page.fill('#name', name);
  await page.fill('#email', email);
  await page.click('#register');
  await page.waitForPath('/konto');
}

/** Tömmer fältet och skriver `text` i det. */
async function replace(page, selector, text) {
  await page.eval(`document.querySelector(${JSON.stringify(selector)}).value = ''`);
  await page.fill(selector, text);
}

/** Väntar tills felen under fälten är `expected`. */
async function errorsAre(page, expected) {
  await until(`felen blev inte ${JSON.stringify(expected)}`, async () => JSON.stringify(await errors(page)) === JSON.stringify(expected));
}

/** Väntar på företagets sida efter en registrering och svarar med id:t. */
async function registeredPage(page) {
  const path = await until('företagets sida visas inte', async () => {
    const path = await page.path();
    return /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(path) && path;
  });
  await until('beskedet visas inte', () => page.text('.m-notice'));
  return path.split('/')[2];
}

/** Trycker Tab tills `target`, ett id eller en text, har fokus, och kontrollerar fokusringen. */
async function tabTo(page, target) {
  for (let i = 0; i < 30; i++) {
    await page.key('Tab');
    if ((await page.focused()) === target) {
      const ring = await page.eval('(() => { const s = getComputedStyle(document.activeElement); return document.activeElement.matches(":focus-visible") && s.outlineStyle !== "none" && parseFloat(s.outlineWidth) > 0 })()');
      assert.ok(ring, `fokusringen syns inte på ${target}`);
      return;
    }
  }
  throw new Error(`Tab når inte ${target}, fokus är på ${await first.focused()}`);
}

test('A1: välkomstläget första gången', async () => {
  await createAccount(first, maya.firstLink(), 'Anna Andersson', 'anna@example.se');
  await first.click('a.m-nav__link[href="/foretag"]');
  await first.waitForPath('/foretag');
  await until('välkomstläget visas inte', async () => (await heading(first)) === 'Ditt första företag');
  assert.ok(await first.eval('!!document.querySelector(".m-ledger-lines .m-card--form .app-org-form")'));
  assert.deepEqual(
    await first.eval('[...document.querySelectorAll(".app-org-form .m-label")].map(l => l.textContent)'),
    ['Organisationsnummer', 'Namn'],
  );
  assert.equal(await first.eval(`document.querySelector(${JSON.stringify(SUBMIT)}).className`), 'm-button m-button--lg m-button--primary m-button--block');
  assert.equal(await first.text(SUBMIT), 'Registrera företag');
  await until('fokus står inte i Organisationsnummer', async () => (await first.focused()) === 'organisationsnummer');
  assert.equal(await first.eval('document.querySelector(\'a.m-nav__link[href="/foretag"]\').getAttribute("aria-current")'), 'page');
});

test('A2: tomt formulär', async () => {
  await first.click(SUBMIT);
  await errorsAre(first, [MISSING_NUMBER, MISSING_NAME]);
  assert.equal(await first.focused(), 'organisationsnummer');
});

test('A3: fel kontrollsiffra', async () => {
  await first.fill(NUMBER, '556677-8898');
  await first.fill(NAME, 'Exempelbolaget AB');
  await first.click(SUBMIT);
  await errorsAre(first, [CHECK_DIGIT]);
  assert.equal(await value(first, NAME), 'Exempelbolaget AB');
});

test('A4: registrering med prefixet 16', async () => {
  await replace(first, NUMBER, '16 5566778899');
  await first.click(SUBMIT);
  exempelId = await registeredPage(first);
  assert.equal(await heading(first), 'Exempelbolaget AB');
  assert.equal(await first.text('.m-notice'), 'Exempelbolaget AB är registrerat i Maya.');
  assert.equal(await first.text('.app-values dd'), '556677-8899');
  await until('fokus står inte på rubriken', async () => (await first.focused()) === 'page-heading');

  const file = new DatabaseSync(join(maya.dataDir, 'org', `${exempelId}.db`), { readOnly: true });
  try {
    assert.deepEqual(
      file.prepare('SELECT * FROM organisation').all().map(row => ({ ...row })),
      [{ id: exempelId, organisationsnummer: '5566778899', name: 'Exempelbolaget AB' }],
    );
  } finally {
    file.close();
  }
});

test('A5: listan och upptaget nummer', async () => {
  await first.click('.app-back');
  await first.waitForPath('/foretag');
  await until('tabellen visas inte', () => first.text('tbody th[scope=row] a'));
  assert.deepEqual(await first.eval('[...document.querySelectorAll("tbody th[scope=row]")].map(th => th.textContent)'), ['Exempelbolaget AB']);

  await first.click('.app-page-head a.m-button');
  await first.waitForPath('/foretag/nytt');
  await first.fill(NUMBER, '5566778899');
  await first.fill(NAME, 'Annat namn AB');
  await first.click(SUBMIT);
  await until('felet om upptaget nummer visas inte', async () => (await errors(first))[0]?.startsWith(TAKEN));
  assert.equal(await first.text('#organisationsnummer-error a'), 'Öppna Exempelbolaget AB');
  assert.equal(await first.eval('document.querySelector("#organisationsnummer-error a").getAttribute("href")'), `/foretag/${exempelId}`);
  assert.equal(readdirSync(join(maya.dataDir, 'org')).filter(f => f.endsWith('.db')).length, 1);
});

test('A6: personnummer', async () => {
  await replace(first, NUMBER, '811218-9876');
  await first.click(SUBMIT);
  await errorsAre(first, [PERSONNUMMER]);
});

test('A7: en annan användare ser inget', async () => {
  await createAccount(second, maya.registrationCode(), 'Bertil Berg', 'bertil@example.se');
  await second.goto(`${maya.url}/foretag`);
  await until('välkomstläget visas inte', async () => (await heading(second)) === 'Ditt första företag');
  await second.goto(`${maya.url}/foretag/${exempelId}`);
  assert.equal(await heading(second), 'Sidan finns inte');
  assert.equal(await second.eval('document.title'), 'Sidan finns inte – Maya');
  assert.equal(await second.eval('document.body.innerText.includes("Exempelbolaget")'), false);
});

test('A8: utan JavaScript', async () => {
  await first.javascript(false);
  try {
    await first.send('Page.navigate', { url: `${maya.url}/foretag/nytt` });
    await first.waitForLoad('/foretag/nytt');
    await first.fill(NUMBER, '802479-1231');
    await first.fill(NAME, 'Föreningen Utan Skript');
    await first.click(SUBMIT);
    await until('företagets sida visas inte', async () => /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(await first.path()));
    await first.waitForLoad(await first.path());
    assert.equal(await first.eval('document.documentElement.hasAttribute("data-hydrated")'), false);
    assert.equal(await first.text('.m-notice'), 'Föreningen Utan Skript är registrerat i Maya.');

    await first.send('Page.navigate', { url: `${maya.url}/foretag/nytt` });
    await first.waitForLoad('/foretag/nytt');
    await first.fill(NUMBER, '802479-1232');
    await first.fill(NAME, 'Felnummer AB');
    await first.click(SUBMIT);
    await until('felet visas inte', async () => (await errors(first)).length > 0);
    await first.waitForLoad('/foretag/nytt');
    assert.deepEqual(await errors(first), [CHECK_DIGIT]);
    assert.equal(await value(first, NUMBER), '802479-1232');
    assert.equal(await value(first, NAME), 'Felnummer AB');
  } finally {
    await first.javascript(true);
  }
});

test('A9: 320 px bredd', async () => {
  await second.setWidth(320);
  await second.goto(`${maya.url}/foretag`);
  await until('välkomstläget visas inte', async () => (await heading(second)) === 'Ditt första företag');
  assert.equal(await fits(second), true, 'välkomstläget');
  await second.setWidth(1280);

  await first.setWidth(320);
  for (const path of ['/foretag/nytt', `/foretag/${exempelId}`, '/foretag']) {
    await first.goto(`${maya.url}${path}`);
    assert.equal(await fits(first), true, path);
  }
  // Tabellen visar företagen som rader under varandra, med uppgifterna under namnet.
  assert.deepEqual(
    await first.eval('[...document.querySelectorAll("tbody tr")].map(tr => [getComputedStyle(tr).display, ...[...tr.children].map(c => getComputedStyle(c).gridColumnStart)])'),
    [['grid', '1', '1', '1'], ['grid', '1', '1', '1']],
  );
});

test('A10: bara tangentbordet', async () => {
  await first.setWidth(1280);
  await first.goto(`${maya.url}/`);
  await tabTo(first, 'Företag');
  await first.key('Enter');
  await first.waitForPath('/foretag');
  await until('listan visas inte', async () => (await heading(first)) === 'Företag');
  await tabTo(first, 'Registrera företag');
  await first.key('Enter');
  await first.waitForPath('/foretag/nytt');
  await until('fokus står inte i Organisationsnummer', async () => (await first.focused()) === 'organisationsnummer');
  await first.send('Input.insertText', { text: '556000-0101' });
  await tabTo(first, 'namn');
  await first.send('Input.insertText', { text: 'Tangentbordet AB' });
  await first.key('Enter');
  await errorsAre(first, [CHECK_DIGIT]);
  assert.equal(await first.focused(), 'organisationsnummer');
  await first.eval('document.querySelector("#organisationsnummer").value = ""');
  await first.send('Input.insertText', { text: '556000-0100' });
  await first.key('Enter');
  await registeredPage(first);
  assert.equal(await heading(first), 'Tangentbordet AB');
});

test('A11: servern går inte att nå', async () => {
  await first.goto(`${maya.url}/foretag/nytt`);
  await first.fill(NUMBER, '212000-0142');
  await first.fill(NAME, 'Utan server AB');
  await maya.halt();
  await first.click(SUBMIT);
  await until('meddelandet visas inte', () => first.text('.app-org-form .m-notice--danger'));
  assert.equal(await first.text('.app-org-form .m-notice--danger'), UNREACHABLE);
  // Meddelandet står ovanför knapparna.
  assert.equal(await first.eval('document.querySelector(".m-notice--danger").nextElementSibling.className'), 'app-org-form__buttons');
  assert.equal(await value(first, NUMBER), '212000-0142');
  assert.equal(await value(first, NAME), 'Utan server AB');
});

test('A12: ett namn på 200 tecken', async () => {
  await maya.restart();
  const words = 'Långa namnet för föreningen med många ord '.repeat(5).slice(0, 199).trimEnd().padEnd(200, 'x');
  const solid = 'Långtnamnutanblanksteg'.repeat(10).slice(0, 200);
  assert.equal(words.length, 200);
  assert.equal(solid.length, 200);
  await first.setWidth(320);
  /** Texten i elementet står på mer än en rad. */
  const wraps = selector => first.eval(`(() => {
    const range = document.createRange();
    range.selectNodeContents(document.querySelector(${JSON.stringify(selector)}));
    return new Set([...range.getClientRects()].map(r => Math.round(r.top))).size > 1;
  })()`);
  /** En extra skärmdump som bevis, med FILM_DIR satt. */
  const shot = async name => { if (filmDir) await first.screenshot(join(filmDir, `a12-${name}.png`)); };

  const ids = [];
  for (const [number, name, label] of [['202100-5489', words, 'ord'], ['559900-0006', solid, 'utan-mellanslag']]) {
    await first.goto(`${maya.url}/foretag/nytt`);
    await first.fill(NUMBER, number);
    await first.fill(NAME, name);
    await first.click(SUBMIT);
    ids.push(await registeredPage(first));
    assert.equal(await heading(first), name);
    assert.equal(await fits(first), true, `företagets sida, ${label}`);
    assert.ok(await wraps('h1'), `rubriken bryts inte, ${label}`);
    assert.ok(await wraps('.m-notice span'), `beskedet bryts inte, ${label}`);
    await shot(`sida-${label}`);
  }

  await first.goto(`${maya.url}/foretag`);
  assert.equal(await fits(first), true, '/foretag');
  for (const id of ids) assert.ok(await wraps(`th a[href="/foretag/${id}"]`), `namnet i tabellen bryts inte, ${id}`);
  await shot('lista');

  // Skärmdumpen visar länken i felet om ett upptaget nummer.
  await first.goto(`${maya.url}/foretag/nytt`);
  await first.fill(NUMBER, '559900-0006');
  await first.fill(NAME, 'Igen AB');
  await first.click(SUBMIT);
  await until('felet om upptaget nummer visas inte', async () => (await errors(first))[0]?.startsWith(TAKEN));
  assert.equal(await first.text('#organisationsnummer-error a'), `Öppna ${solid}`);
  assert.ok(await wraps('#organisationsnummer-error a'), 'länken bryts inte');
  assert.equal(await fits(first), true, '/foretag/nytt med länken');
});
