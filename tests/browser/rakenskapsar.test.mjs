// Acceptanstesten 2–10 och 12 i spec 005, räkenskapsår, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra. Servern räknar med att i dag är 2026-12-22, som specen. Punkterna 1, 11 och 13
// finns i crates/maya-server/tests/rakenskapsar.rs och mcp.rs.

import assert from 'node:assert/strict';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { after, before, test as nodeTest } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

// Det första fönstret och ett privat fönster för den andra användaren.
let maya, first, second;
// Exempelbolaget AB, och det andra företaget i punkt 10.
let exempelId, andraId;

before(async () => {
  maya = await startMaya({ env: { MAYA_TODAY: '2026-12-22' } });
  [first, second] = await Promise.all([startBrowser(), startBrowser()]);
  await createAccount(first, maya.firstLink(), 'Anna Andersson', 'anna@example.se');
  exempelId = await register(first, '556677-8899', 'Exempelbolaget AB');
});

after(async () => {
  for (const browser of [first, second]) await browser?.close();
  await maya?.stop();
});

// Med FILM_DIR satt spelar varje test in en film eller tar en skärmdump av fönstret som testet
// använder, som bevis i planen. Utan den körs testerna som vanligt.
const filmDir = process.env.FILM_DIR;
const SCREENSHOTS = new Set(['A2', 'A4', 'A9']);
const pageFor = { A12: () => second };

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
    await page.setWidth(1280);
    await page.startFilm();
    try { await fn(); } finally { await page.stopFilm(`${file}.webm`); }
  });
}

const SUBMIT = '.app-org-form button[type=submit]';
const CARD = '#rakenskapsar-heading';
const NO_YEAR = 'Företaget har inget räkenskapsår i Maya än. Lägg till det år som bokföringen ska börja med.';
const NOT_FIRST_DAY = 'Ett räkenskapsår börjar den första dagen i en månad. Kryssa i rutan om företaget startade den här dagen.';
const NO_JAVASCRIPT = 'Att lägga till nästa år, stänga och ta bort kräver JavaScript.';
const PERSON = 'Ska en fysisk person beskattas för hela eller en del av bolagets inkomst?';

const errors = page => page.eval('[...document.querySelectorAll(".m-field__error")].map(e => e.textContent)');
const value = (page, selector) => page.eval(`document.querySelector(${JSON.stringify(selector)}).value`);
const fits = page => page.eval('document.documentElement.scrollWidth <= innerWidth');
/** Värdena i Företagsuppgifter, som `{ Namn: 'Exempelbolaget AB', ... }`. */
const details = page => page.eval('Object.fromEntries([...document.querySelectorAll(".app-org-details .app-values > div")].map(d => [d.querySelector("dt").textContent, d.querySelector("dd").textContent]))');
/** Tabellens rader: perioden, kommentarerna, statusen och knapparna. */
const rows = page => page.eval(`[...document.querySelectorAll(".app-years tbody tr")].map(tr => ({
  period: tr.querySelector("th .m-num").textContent,
  notes: [...tr.querySelectorAll("th .m-table__note")].map(n => n.textContent),
  status: tr.querySelector("td .m-chip").textContent,
  stangt: tr.querySelector("td .m-table__note")?.textContent ?? null,
  buttons: [...tr.querySelectorAll("button")].map(b => b.textContent + (b.disabled ? " (inaktiv)" : "")),
}))`);
const noticeText = page => page.text('.m-notice');

async function createAccount(page, link, name, email) {
  await page.authenticator();
  await page.goto(link);
  await until('formuläret för nytt konto visas inte', () => page.eval('!!document.querySelector("#name")'));
  await page.fill('#name', name);
  await page.fill('#email', email);
  await page.click('#register');
  await page.waitForPath('/konto');
}

/** Registrerar ett företag med formuläret och svarar med id:t. */
async function register(page, number, name) {
  await page.goto(`${maya.url}/foretag/nytt`);
  await page.fill('#organisationsnummer', number);
  await page.fill('#namn', name);
  await page.click(SUBMIT);
  const path = await until('företagets sida visas inte', async () => {
    const path = await page.path();
    return /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(path) && path;
  });
  await page.hydrated();
  return path.split('/')[2];
}

/** Väljer företagsform i `<select>`, som när användaren väljer i listan. */
async function choose(page, form) {
  await page.click('#foretagsform');
  await page.eval(`(() => {
    const s = document.querySelector("#foretagsform");
    s.value = ${JSON.stringify(form)};
    s.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
}

async function replace(page, selector, text) {
  await page.eval(`document.querySelector(${JSON.stringify(selector)}).value = ''`);
  await page.fill(selector, text);
}

async function errorsAre(page, expected) {
  await until(`felen blev inte ${JSON.stringify(expected)}`, async () => JSON.stringify(await errors(page)) === JSON.stringify(expected));
}

async function noticeIs(page, expected) {
  await until(`beskedet blev inte "${expected}"`, async () => (await noticeText(page)) === expected);
}

/** Klickar på knappen med `label` och bekräftar i dialogen. */
async function confirmWith(page, label) {
  await page.click(`button[aria-label="${label}"]`);
  await until('dialogen öppnas inte', async () => (await page.focused()) === 'year-dialog-cancel');
  await page.click('#year-dialog-confirm');
}

/** Trycker Tab tills `target` har fokus. */
async function tabTo(page, target) {
  for (let i = 0; i < 40; i++) {
    await page.key('Tab');
    if ((await page.focused()) === target) return;
  }
  throw new Error(`Tab når inte ${target}, fokus är på ${await page.focused()}`);
}

test('A2: företaget utan räkenskapsår', async () => {
  await first.goto(`${maya.url}/foretag/${exempelId}`);
  const values = await details(first);
  assert.equal(values['Företagsform'], 'Inte angiven');
  assert.equal(values['Räkenskapsår'], 'Inget räkenskapsår än');
  assert.deepEqual(Object.keys(values).slice(0, 4), ['Organisationsnummer', 'Namn', 'Företagsform', 'Räkenskapsår']);
  assert.equal(await first.text(CARD), 'Räkenskapsår');
  assert.equal(await first.text('.app-years-empty p'), NO_YEAR);
  assert.equal(await first.text('.app-years-empty a.m-button'), 'Lägg till räkenskapsår');
  assert.equal(await first.eval('document.querySelector(".app-years-empty a.m-button").getAttribute("href")'), `/foretag/${exempelId}/rakenskapsar/nytt`);
  assert.equal(await first.eval('!!document.querySelector(".app-years table")'), false);
});

test('A3: tomt formulär', async () => {
  await first.click('.app-years-empty a.m-button');
  await first.waitForPath(`/foretag/${exempelId}/rakenskapsar/nytt`);
  assert.equal(await first.eval('document.title'), 'Lägg till räkenskapsår – Maya');
  await first.click(SUBMIT);
  await errorsAre(first, ['Välj företagsform.', 'Skriv startdatum.', 'Skriv slutdatum.']);
  assert.equal(await first.focused(), 'foretagsform');
});

test('A4: frågan för handelsbolag', async () => {
  await choose(first, 'handelsbolag');
  await until('frågan visas inte', () => first.eval('!document.querySelector("fieldset").hidden'));
  assert.equal(await first.text('fieldset legend'), PERSON);
  assert.deepEqual(await first.eval('[...document.querySelectorAll("fieldset input[type=radio]")].map(r => r.value)'), ['ja', 'nej']);
  assert.deepEqual(await first.eval('[...document.querySelectorAll("fieldset .m-check")].map(l => l.textContent)'), ['Ja', 'Nej']);
});

test('A5: start som inte är den första i månaden', async () => {
  await choose(first, 'aktiebolag');
  await until('frågan döljs inte', () => first.eval('document.querySelector("fieldset").hidden'));
  await first.fill('#start', '2025-07-15');
  await first.fill('#slut', '2026-06-30');
  await first.click(SUBMIT);
  await errorsAre(first, [NOT_FIRST_DAY]);
  assert.equal(await value(first, '#start'), '2025-07-15');
  assert.equal(await value(first, '#slut'), '2026-06-30');
  assert.equal(await value(first, '#foretagsform'), 'aktiebolag');
});

test('A6: företagets första räkenskapsår', async () => {
  await first.click('#forsta');
  await first.click(SUBMIT);
  await first.waitForPath(`/foretag/${exempelId}`);
  await noticeIs(first, 'Räkenskapsåret 2025-07-15 – 2026-06-30 är tillagt.');
  await until('fokus står inte på kortets rubrik', async () => (await first.focused()) === 'rakenskapsar-heading');
  assert.deepEqual(await rows(first), [
    { period: '2025-07-15 – 2026-06-30', notes: ['Har tagit slut', 'Företagets första räkenskapsår'], status: 'Öppet', stangt: null, buttons: ['Stäng året', 'Ta bort'] },
  ]);
  const values = await details(first);
  assert.equal(values['Företagsform'], 'Aktiebolag');
  assert.equal(values['Räkenskapsår'], '1 juli – 30 juni');
  // Beskedet står direkt ovanför kortet.
  assert.ok(await first.eval('document.querySelector(".m-notice").nextElementSibling.querySelector("#rakenskapsar-heading") !== null'));
});

test('A7: nästa år', async () => {
  assert.equal(await first.text('#next-year-hint'), 'Nästa år blir 2026-07-01 – 2027-06-30.');
  await first.click('#next-year');
  await noticeIs(first, 'Räkenskapsåret 2026-07-01 – 2027-06-30 är tillagt.');
  assert.equal((await rows(first))[0].period, '2026-07-01 – 2027-06-30');
  assert.equal(await first.text('#next-year-hint'), 'Nästa år blir 2027-07-01 – 2028-06-30.');
  assert.equal(await first.focused(), 'rakenskapsar-heading');
});

test('A8: ta bort och stäng', async () => {
  await first.click('#next-year');
  await noticeIs(first, 'Räkenskapsåret 2027-07-01 – 2028-06-30 är tillagt.');
  await confirmWith(first, 'Ta bort räkenskapsåret 2027-07-01 – 2028-06-30');
  await noticeIs(first, 'Räkenskapsåret 2027-07-01 – 2028-06-30 är borttaget.');
  await confirmWith(first, 'Stäng räkenskapsåret 2025-07-15 – 2026-06-30');
  await noticeIs(first, 'Räkenskapsåret 2025-07-15 – 2026-06-30 är stängt.');
  assert.deepEqual(await rows(first), [
    { period: '2026-07-01 – 2027-06-30', notes: ['Pågår'], status: 'Öppet', stangt: null, buttons: ['Ta bort'] },
    { period: '2025-07-15 – 2026-06-30', notes: ['Företagets första räkenskapsår'], status: 'Stängt', stangt: '2026-12-22 av Anna Andersson', buttons: [] },
  ]);
  assert.equal(await first.eval('document.querySelector(".app-years tbody tr:last-child .m-chip svg").getAttribute("aria-hidden")'), 'true');
});

test('A9: stängningen går inte att ta bort', async () => {
  const file = new DatabaseSync(join(maya.dataDir, 'org', `${exempelId}.db`));
  try {
    assert.throws(() => file.exec('UPDATE rakenskapsar SET stangt_at = NULL'), /stays closed/);
    assert.throws(() => file.exec('DELETE FROM handelse'), /never deleted/);
    assert.equal(file.prepare('SELECT count(*) AS n FROM rakenskapsar WHERE stangt_at IS NOT NULL').get().n, 1);
  } finally {
    file.close();
  }
  // Skärmdumpen visar sidan efter punkt 8.
  await first.goto(`${maya.url}/foretag/${exempelId}`);
});

test('A10: 320 px, tangentbordet och utan JavaScript', async () => {
  andraId = await register(first, '556000-1116', 'Andra bolaget AB');
  await first.goto(`${maya.url}/foretag/${andraId}/rakenskapsar/nytt`);
  await choose(first, 'aktiebolag');
  await first.fill('#start', '2025-01-01');
  await until('slutdatum fylls inte i', async () => (await value(first, '#slut')) === '2025-12-31');
  await first.click(SUBMIT);
  await first.waitForPath(`/foretag/${andraId}`);
  await noticeIs(first, 'Räkenskapsåret 2025-01-01 – 2025-12-31 är tillagt.');

  await first.setWidth(320);
  await first.goto(`${maya.url}/foretag/${andraId}`);
  assert.ok(await fits(first), 'företagets sida rullar i sidled');
  // Knapparna står under perioden, vänsterställda, "Stäng året" först.
  const layout = await first.eval(`(() => {
    const tr = document.querySelector(".app-years tbody tr");
    const th = tr.querySelector("th").getBoundingClientRect();
    return [...tr.querySelectorAll("button")].map(b => { const r = b.getBoundingClientRect(); return { text: b.textContent, below: r.top >= th.bottom, left: r.left - th.left }; });
  })()`);
  assert.equal(layout.length, 2);
  assert.equal(layout[0].text, 'Stäng året');
  assert.ok(layout.every(b => b.below), JSON.stringify(layout));
  assert.equal(layout[0].left, 0, JSON.stringify(layout));

  // Bara tangentbordet: dialogen öppnas med fokus på Avbryt, Esc stänger den.
  await tabTo(first, 'close-2025-01-01');
  await first.key('Enter');
  await until('fokus står inte på Avbryt', async () => (await first.focused()) === 'year-dialog-cancel');
  await first.key('Escape');
  await until('dialogen stängs inte', () => first.eval('!document.querySelector("[role=dialog]")'));
  assert.equal(await first.focused(), 'close-2025-01-01');
  await first.key('Enter');
  await until('fokus står inte på Avbryt', async () => (await first.focused()) === 'year-dialog-cancel');
  await first.key('Tab');
  assert.equal(await first.focused(), 'year-dialog-confirm');
  await first.key('Enter');
  await noticeIs(first, 'Räkenskapsåret 2025-01-01 – 2025-12-31 är stängt.');
  assert.ok(await fits(first), 'företagets sida rullar i sidled efter stängningen');

  // Utan JavaScript, för ett tredje företag.
  await first.javascript(false);
  try {
    await first.send('Page.navigate', { url: `${maya.url}/foretag/nytt` });
    await first.waitForLoad('/foretag/nytt');
    await first.fill('#organisationsnummer', '556222-3338');
    await first.fill('#namn', 'Tredje bolaget AB');
    await first.click(SUBMIT);
    const tredje = await until('företagets sida visas inte', async () => {
      const path = await first.path();
      return /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(path) && path.split('/')[2];
    });
    await first.waitForLoad(`/foretag/${tredje}`);
    await first.send('Page.navigate', { url: `${maya.url}/foretag/${tredje}/rakenskapsar/nytt` });
    await first.waitForLoad(`/foretag/${tredje}/rakenskapsar/nytt`);
    assert.ok(await fits(first), 'formuläret rullar i sidled');
    assert.equal(await first.eval('document.querySelector("fieldset").hidden'), false);
    assert.equal(await first.text('fieldset legend'), 'Bara för handelsbolag, kommanditbolag, samfällighetsföreningar och andra juridiska personer');
    await first.eval('document.querySelector("#foretagsform").value = "stiftelse"');
    await first.fill('#start', '2026-01-01');
    await first.fill('#slut', '2026-12-31');
    await first.click(SUBMIT);
    await first.waitForLoad(`/foretag/${tredje}`);
    await noticeIs(first, 'Räkenskapsåret 2026-01-01 – 2026-12-31 är tillagt.');
    assert.equal(await first.text('#years-no-javascript'), NO_JAVASCRIPT);
    assert.ok(await first.eval('[...document.querySelectorAll(".app-years button")].every(b => b.disabled)'));
    assert.ok(await fits(first), 'företagets sida rullar i sidled utan JavaScript');
  } finally {
    await first.javascript(true);
    await first.setWidth(1280);
  }
});

test('A12: en annan användare', async () => {
  await createAccount(second, maya.registrationCode(), 'Bertil Berg', 'bertil@example.se');
  await second.goto(`${maya.url}/foretag/${exempelId}/rakenskapsar/nytt`);
  assert.equal(await second.text('h1'), 'Sidan finns inte');
  assert.equal(await second.eval('document.body.innerText.includes("Exempelbolaget")'), false);
  const status = await second.eval(`fetch(${JSON.stringify(`/foretag/${exempelId}/rakenskapsar/nytt`)}).then(r => r.status)`);
  assert.equal(status, 404);
});
