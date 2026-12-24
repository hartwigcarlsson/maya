// Acceptanstesten 2–8, 10 och 11 i spec 006, kontoplan, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra. Punkterna 1, 9 och 12 finns i crates/maya-server/tests/kontoplan.rs och mcp.rs.

import assert from 'node:assert/strict';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { after, before, test as nodeTest } from 'node:test';

import { oauthClient, startBrowser, startMaya, until } from './cdp.mjs';

let maya, first;
// Klienten i testet, som AI-klienten i punkt 9–11, och dess access token.
let claude, access;
// Exempelbolaget AB.
let exempelId;

before(async () => {
  maya = await startMaya();
  first = await startBrowser();
  await createAccount(first, maya.firstLink(), 'Anna Andersson', 'anna@example.se');
  exempelId = await register(first, '556677-8899', 'Exempelbolaget AB');
  await addYear(first, exempelId, 'aktiebolag');
});

after(async () => {
  await claude?.close();
  await first?.close();
  await maya?.stop();
});

// Med FILM_DIR satt spelar varje test in en film eller tar en skärmdump, som bevis i planen.
const filmDir = process.env.FILM_DIR;
const SCREENSHOTS = new Set(['A2']);

function test(name, fn) {
  const id = name.split(':')[0];
  return nodeTest(name, async () => {
    if (!filmDir) return fn();
    const file = join(filmDir, id.toLowerCase());
    if (SCREENSHOTS.has(id)) {
      try { await fn(); } finally { await first.screenshot(`${file}.png`); }
      return;
    }
    await first.startFilm();
    try { await fn(); } finally { await first.stopFilm(`${file}.webm`); }
  });
}

const SUBMIT = '.app-org-form button[type=submit]:not([name=avbryt])';
const INGRESS = 'Maya skapar kontoplanen från ett urval av 130 konton ur BAS-kontoplanen 2026, de som ett litet aktiebolag brukar behöva. Konton som saknas lägger du till själv, eller låter en AI-klient föreslå.';

const kontoplan = rest => `/foretag/${exempelId}/kontoplan${rest ?? ''}`;
const errors = page => page.eval('[...document.querySelectorAll(".m-field__error")].map(e => e.textContent.trim())');
const value = (page, selector) => page.eval(`document.querySelector(${JSON.stringify(selector)}).value`);
const noticeText = page => page.eval('document.querySelector(".m-notice")?.textContent.trim() ?? null');
const status = page => page.eval('document.querySelector("#konton-status")?.textContent.replace(/\\s+/g, " ").trim() ?? null');
/** Raderna i kontotabellen: numret, namnet, kommentaren och statusen. */
const rows = page => page.eval(`[...document.querySelectorAll(".app-konto-table tbody tr[id]")].map(tr => ({
  nummer: tr.querySelector("th").textContent,
  namn: tr.querySelector("td .app-konto-name").textContent,
  note: tr.querySelector("td .m-table__note")?.textContent ?? null,
  status: tr.querySelector(".m-chip")?.textContent ?? null,
}))`);
/** Gruppraden ovanför kontot. */
const groupOf = (page, nummer) => page.eval(`document.querySelector("#konto-${nummer}").closest("tbody").querySelector("th[scope=rowgroup]").textContent`);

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
  await page.click('.app-org-form button[type=submit]');
  const path = await until('företagets sida visas inte', async () => {
    const path = await page.path();
    return /^\/foretag\/[A-Za-z0-9_-]{21}$/.test(path) && path;
  });
  await page.hydrated();
  return path.split('/')[2];
}

/** Lägger till räkenskapsåret 2026 med företagsformen, med ett vanligt POST från sidan. */
async function addYear(page, id, form) {
  const status = await page.eval(`fetch("/foretag/${id}/rakenskapsar/nytt", {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: "foretagsform=${form}&forsta=1&start=2026-01-01&slut=2026-12-31",
  }).then(r => r.url)`);
  assert.equal(new URL(status).pathname, `/foretag/${id}`);
}

async function replace(page, selector, text) {
  await page.eval(`document.querySelector(${JSON.stringify(selector)}).value = ''`);
  await page.fill(selector, text);
}

async function noticeIs(page, expected) {
  await until(`beskedet blev inte "${expected}"`, async () => (await noticeText(page)) === expected);
}

test('A2: företaget utan kontoplan', async () => {
  await first.goto(`${maya.url}/foretag/${exempelId}`);
  assert.equal(await first.text('#kontoplan-heading'), 'Kontoplan');
  assert.equal(await first.text('.app-kontoplan-card p'), 'Företaget har ingen kontoplan i Maya än.');
  const button = await first.eval('(() => { const a = document.querySelector(".app-kontoplan-card a.m-button"); return [a.textContent, a.getAttribute("href"), a.className, a.querySelector("svg").getAttribute("width")]; })()');
  assert.deepEqual(button, ['Skapa kontoplan', kontoplan('/ny'), 'm-button m-button--md m-button--primary', '18']);
  // Kortet står under "Räkenskapsår".
  assert.ok(await first.eval('document.querySelector(".app-years").compareDocumentPosition(document.querySelector(".app-kontoplan-card")) & Node.DOCUMENT_POSITION_FOLLOWING'));
  assert.equal(await first.eval('document.querySelector(".m-page > p.page-text:last-child").textContent'), 'Bokföring kommer i en senare version av Maya.');
});

test('A3: "Skapa kontoplan" med de 130 kontona', async () => {
  await first.click('.app-kontoplan-card a.m-button');
  await first.waitForPath(kontoplan('/ny'));
  assert.equal(await first.eval('document.title'), 'Skapa kontoplan – Maya');
  assert.equal(await first.text('h1'), 'Skapa kontoplan');
  assert.equal(await first.text('.app-kontoplan-lead'), INGRESS);
  await first.click('details summary');
  assert.equal(await first.text('details summary'), 'Visa de 130 kontona');
  assert.equal(await first.eval('document.querySelector("details").open'), true);
  const table = await first.eval('[...document.querySelectorAll("details tbody tr")].map(tr => [...tr.children].map(c => c.textContent))');
  assert.equal(table.length, 130);
  assert.deepEqual(table.find(r => r[0] === '1930'), ['1930', 'Företagskonto', '19 Kassa och bank']);
  assert.deepEqual(table.find(r => r[0] === '2081'), ['2081', 'Aktiekapital', '20 Eget kapital']);
  const bas = await first.eval('(() => { const a = document.querySelector("a[href=\\"https://www.bas.se/kontoplaner/\\"]"); return [a.textContent, a.target, a.rel, a.querySelector("svg").getAttribute("width")]; })()');
  assert.deepEqual(bas, ['BAS-kontoplanen på bas.se (öppnas i ny flik)', '_blank', 'noopener', '16']);
  // Exempelbolaget är ett aktiebolag, så sidan har inget besked om eget kapital.
  assert.equal(await noticeText(first), null);
});

test('A4: kontoplanen skapas', async () => {
  await first.click(SUBMIT);
  await first.waitForPath(kontoplan());
  await noticeIs(first, 'Kontoplanen är skapad med 130 konton.');
  await until('fokus står inte på rubriken', async () => (await first.focused()) === 'page-heading');
  assert.equal(await status(first), 'Visar 130 konton');
  assert.equal(await first.eval('document.title'), 'Kontoplan – Exempelbolaget AB – Maya');
  assert.match(await first.text('.app-kontoplan-meta'), /^BAS 2026, urval för aktiebolag · skapad \d{4}-\d{2}-\d{2} av Anna Andersson$/);
  const tabs = await first.eval('[...document.querySelectorAll("nav[aria-label=Kontoklass] a.m-tab")].map(a => a.textContent + (a.getAttribute("aria-current") === "true" ? " (vald)" : ""))');
  assert.deepEqual(tabs, ['Alla130 (vald)', '1 Tillgångar15', '2 Eget kapital och skulder36', '3 Intäkter12', '4 Varor och material4', '5–6 Övriga externa kostnader34', '7 Personal och avskrivningar18', '8 Finansiella poster och resultat11']);
  assert.equal(await groupOf(first, 1930), '19 Kassa och bank');

  await first.goto(`${maya.url}/foretag/${exempelId}`);
  assert.equal(await first.text('.app-kontoplan-card p'), 'BAS 2026, urval för aktiebolag · 130 konton');
  assert.equal(await first.text('.app-kontoplan-card a.m-button'), 'Visa kontoplan');
});

test('A5: flik och sökning', async () => {
  await first.goto(`${maya.url}${kontoplan()}`);
  await first.click('nav[aria-label=Kontoklass] a.m-tab:nth-child(2)');
  await first.waitForPath(kontoplan('?klass=1'));
  await first.fill('#sok', '1930');
  await first.click('.app-konto-search button');
  await first.waitForPath(kontoplan('?klass=1&sok=1930'));
  assert.deepEqual(await rows(first), [{ nummer: '1930', namn: 'Företagskonto', note: null, status: null }]);
  assert.equal(await groupOf(first, 1930), '19 Kassa och bank');
  assert.equal(await status(first), 'Visar 1 av 130 konton Rensa sökningen');

  await replace(first, '#sok', 'övriga externa');
  await first.click('.app-konto-search button');
  await first.waitForPath(kontoplan('?klass=1&sok=%C3%B6vriga+externa'));
  assert.equal(await first.text('.app-konto-empty p'), 'Inga konton i 1 Tillgångar matchar "övriga externa".');
  assert.equal(await first.text('.app-konto-empty p:nth-child(2)'), '4 konton i andra kontoklasser matchar. Visa alla träffar');
  await first.click('.app-konto-empty a');
  await first.waitForPath(kontoplan('?sok=%C3%B6vriga+externa'));
  assert.deepEqual((await rows(first)).map(r => r.nummer), ['6590', '6990', '6991', '6992']);
  assert.equal(await groupOf(first, 6590), '65 Övriga externa tjänster');
  assert.equal(await groupOf(first, 6990), '69 Övriga externa kostnader');
});

test('A6: lägg till konto', async () => {
  await first.click('.app-page-head a.m-button');
  await first.waitForPath(kontoplan('/nytt-konto'));
  assert.equal(await first.eval('document.title'), 'Lägg till konto – Maya');
  await first.fill('#nummer', '6212');
  await until('gruppen visas inte', async () => (await first.text('#kontogrupp')) === 'Kontogrupp 62 Tele, data och post');
  await replace(first, '#nummer', '1930');
  await first.fill('#namn', 'Bank');
  await first.click(SUBMIT);
  await until('felet visas inte', async () => JSON.stringify(await errors(first)) === JSON.stringify(['Konto 1930 finns redan: Företagskonto.']));
  assert.equal(await value(first, '#nummer'), '1930');
  assert.equal(await value(first, '#namn'), 'Bank');

  await replace(first, '#nummer', '6994');
  await replace(first, '#namn', 'Testkonto');
  await first.click(SUBMIT);
  await first.waitForPath(kontoplan('?klass=6'));
  await noticeIs(first, 'Konto 6994 Testkonto är tillagt i kontogrupp 69 Övriga externa kostnader.');
  assert.equal(await first.eval('location.hash'), '#konto-6994');
  assert.equal(await first.text('nav[aria-label=Kontoklass] a[aria-current=true]'), '5–6 Övriga externa kostnader35');
  assert.deepEqual((await rows(first)).find(r => r.nummer === '6994'), { nummer: '6994', namn: 'Testkonto', note: 'Eget konto', status: null });
  const visible = await first.eval('(() => { const r = document.querySelector("#konto-6994").getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()');
  assert.ok(visible, 'raden 6994 syns inte i fönstret');
});

test('A7: byt namn och inaktivera', async () => {
  await first.click('a[aria-label="Ändra konto 6994 Testkonto"]');
  await first.waitForPath(kontoplan('/konto/6994'));
  assert.equal(await first.eval('document.title'), 'Konto 6994 Testkonto – Maya');
  await replace(first, '#namn', 'Avgifter för prov');
  await first.click('#aktiv');
  await first.click(SUBMIT);
  await first.waitForPath(kontoplan('?klass=6&inaktiva=1'));
  await noticeIs(first, 'Konto 6994 heter nu Avgifter för prov. Konto 6994 Avgifter för prov är inaktiverat. Det visas när du väljer Visa inaktiva.');
  assert.deepEqual((await rows(first)).find(r => r.nummer === '6994'), { nummer: '6994', namn: 'Avgifter för prov', note: 'Eget konto', status: 'Inaktivt' });

  // Utan inaktiva syns kontot inte, och kryssrutan skickar formuläret själv.
  await first.click('#inaktiva');
  await first.waitForPath(kontoplan('?klass=6'));
  assert.equal((await rows(first)).find(r => r.nummer === '6994'), undefined);
  await first.click('#inaktiva');
  await first.waitForPath(kontoplan('?klass=6&inaktiva=1'));
  assert.ok((await rows(first)).find(r => r.nummer === '6994'));

  await first.click('a[aria-label="Ändra konto 6994 Avgifter för prov"]');
  await first.waitForPath(kontoplan('/konto/6994'));
  await first.click(SUBMIT);
  await first.waitForPath(kontoplan('?klass=6&inaktiva=1'));
  await noticeIs(first, 'Inget ändrades på konto 6994.');

  await first.goto(`${maya.url}${kontoplan('/konto/6994')}`);
  const history = await first.eval('[...document.querySelectorAll(".app-history tbody tr")].map(tr => [tr.children[1].textContent, tr.children[2].textContent])');
  assert.deepEqual(history, [
    ['Inaktiverat', 'Anna Andersson'],
    ['Namnet ändrat från "Testkonto" till "Avgifter för prov"', 'Anna Andersson'],
    ['Tillagt', 'Anna Andersson'],
  ]);
});

test('A8: ta bort konto', async () => {
  await first.click('#remove-konto');
  await until('dialogen öppnas inte', async () => (await first.focused()) === 'konto-dialog-cancel');
  assert.equal(await first.text('#konto-dialog-heading'), 'Ta bort konto 6994 Avgifter för prov?');
  assert.deepEqual(await first.eval('[...document.querySelectorAll(".app-dialog__text")].map(p => p.textContent)'), [
    'Kontot försvinner ur kontoplanen. Att det fanns och togs bort sparas i företagets historik.',
    'Du kan lägga till numret igen.',
  ]);
  await first.key('Escape');
  await until('dialogen stängs inte', () => first.eval('!document.querySelector("[role=dialog]")'));
  assert.equal(await first.focused(), 'remove-konto');
  await first.click('#remove-konto');
  await until('dialogen öppnas inte', async () => (await first.focused()) === 'konto-dialog-cancel');
  await first.click('#konto-dialog-confirm');
  await first.waitForPath(kontoplan('?klass=6&inaktiva=1'));
  await noticeIs(first, 'Konto 6994 Avgifter för prov är borttaget.');
  assert.equal((await rows(first)).find(r => r.nummer === '6994'), undefined);

  const file = new DatabaseSync(join(maya.dataDir, 'org', `${exempelId}.db`));
  try {
    const typer = file.prepare('SELECT typ FROM kontohandelse WHERE nummer = 6994 ORDER BY id').all().map(r => r.typ);
    assert.deepEqual(typer, ['tillagt', 'namn_andrat', 'inaktiverat', 'borttaget']);
  } finally {
    file.close();
  }
});

/** Ger klienten i testet tillgång med passkeyn och sparar ett förslag. Svarar med förslagets id. */
async function propose(motivering, andringar) {
  if (!access) {
    claude = await oauthClient(maya, { name: 'Claude Code (maya)' });
    assert.equal(claude.scope, 'read propose');
    await first.goto(claude.start());
    await first.click('.app-grant__buttons .m-button--primary');
    const answer = await claude.answer();
    access = (await claude.exchange(answer.code)).access_token;
  }
  const saved = await claude.callTool(access, 'propose_kontoandringar', { organisation_id: exempelId, motivering, andringar });
  assert.equal(saved.status, 200);
  assert.equal(saved.isError, false, saved.text);
  assert.equal(saved.structured.status, 'vantar');
  return saved.structured.id;
}

const besked = page => page.eval('document.querySelector("#forslag-besked")?.textContent.replace(/\\s+/g, " ").trim() ?? null');
/** Raderna i ett förslags tabell: ändring, konto, namn och kommentaren under namnet. */
const andringar = (page, selector) => page.eval(`[...document.querySelectorAll(${JSON.stringify(selector)} + " tbody tr")].map(tr => [...tr.children].map(c => c.textContent.trim()))`);
/** Det senaste beslutade förslaget: rubriken och statusen. */
const senaste = page => page.eval(`(() => { const li = document.querySelector("#beslutade li"); return li && { id: li.id, rubrik: li.querySelector("h3").textContent, status: li.querySelector(".m-chip").textContent.trim(), check: !!li.querySelector(".m-chip svg") }; })()`);
const fil = query => {
  const file = new DatabaseSync(join(maya.dataDir, 'org', `${exempelId}.db`));
  try { return file.prepare(query).all(); } finally { file.close(); }
};

test('A10: godkänn och ångra ett förslag', async () => {
  const motivering = 'Företaget betalar för molntjänster varje månad.';
  const id = await propose(motivering, [{ typ: 'lagg_till', nummer: 6995, namn: 'Molntjänster' }]);
  await first.goto(`${maya.url}${kontoplan()}`);
  assert.equal(await first.text('#forslag h2'), '1 förslag väntar på ditt godkännande');
  assert.equal(await first.text('#forslag > p'), 'Förslagen kommer från AI-klienter. Inget i kontoplanen ändras förrän du har godkänt.');
  assert.equal(await first.text(`#forslag-${id} h3`), 'Förslag från Claude Code (maya)');
  assert.match(await first.text(`#forslag-${id} .app-forslag__meta`), /^\d{4}-\d{2}-\d{2} \d{2}:\d{2} · 1 ändring · genom din tillgång$/);
  assert.equal(await first.text(`#forslag-${id} blockquote`), motivering);
  assert.deepEqual(await andringar(first, `#forslag-${id}`), [['Lägg till', '6995', 'MolntjänsterKontogrupp 69 Övriga externa kostnader']]);

  await first.click(`#forslag-${id}-godkann`);
  await until('beskedet visas inte', async () => (await besked(first)) === 'Förslaget från Claude Code (maya) är godkänt. 1 ändring är gjord. Ångra');
  await until('fokus står inte på beskedet', async () => (await first.focused()) === 'forslag-besked');
  // Beskedet står där kortet stod, ovanför kontona.
  assert.equal(await first.eval('document.querySelector("#forslag-besked").compareDocumentPosition(document.querySelector(".app-konton")) & Node.DOCUMENT_POSITION_FOLLOWING'), 4);
  assert.equal(await first.eval('document.querySelector("#forslag")'), null);
  assert.deepEqual((await rows(first)).find(r => r.nummer === '6995'), { nummer: '6995', namn: 'Molntjänster', note: 'Eget konto', status: null });
  assert.deepEqual(await senaste(first), { id: `beslutat-${id}`, rubrik: 'Claude Code (maya)', status: 'Godkänt', check: true });

  await first.click('#forslag-besked-angra');
  await until('beskedet visas inte', async () => (await besked(first)) === 'Förslaget från Claude Code (maya) är ångrat. Kontona är som före förslaget.');
  assert.equal((await rows(first)).find(r => r.nummer === '6995'), undefined);
  assert.deepEqual(await senaste(first), { id: `beslutat-${id}`, rubrik: 'Claude Code (maya)', status: 'Ångrat', check: false });
  assert.deepEqual(fil('SELECT typ, forslag_id FROM kontohandelse WHERE nummer = 6995 ORDER BY id').map(r => [r.typ, r.forslag_id]), [['tillagt', id], ['borttaget', id]]);
});

test('A11: ett förslag som inte går att godkänna', async () => {
  const id = await propose('Programvarorna behöver ett eget konto.', [{ typ: 'lagg_till', nummer: 6960, namn: 'Programvaror' }]);
  // 6960 läggs till i webben innan förslaget öppnas.
  await first.goto(`${maya.url}${kontoplan('/nytt-konto')}`);
  await first.fill('#nummer', '6960');
  await first.fill('#namn', 'Programvaror');
  await first.click(SUBMIT);
  await first.waitForPath(kontoplan('?klass=6'));

  const hinder = 'Förslaget går inte att godkänna: konto 6960 finns redan (Programvaror). Avvisa det och be programmet föreslå på nytt.';
  assert.equal(await first.text(`#forslag-${id}-hinder`), hinder);
  assert.deepEqual(await andringar(first, `#forslag-${id}`), [['Lägg till', '6960', 'ProgramvarorKontogrupp 69 Övriga externa kostnaderGår inte: konto 6960 finns redan (Programvaror).']]);
  const knapp = await first.eval(`(() => { const b = document.querySelector("#forslag-${id}-godkann"); return [b.disabled, b.getAttribute("aria-describedby")]; })()`);
  assert.deepEqual(knapp, [true, `forslag-${id}-hinder`]);
  const notes = await first.eval('[...document.querySelectorAll("#konto-6960 .m-table__note")].map(n => n.textContent)');
  assert.deepEqual(notes, ['Eget konto', 'I ett förslag som väntar']);

  await first.goto(`${maya.url}${kontoplan('/konto/6960')}`);
  assert.equal(await noticeText(first), 'Ett förslag från Claude Code (maya) vill lägga till ett konto med det här numret. Visa förslaget');
  assert.equal(await first.eval('document.querySelector(".m-notice a").getAttribute("href")'), kontoplan(`#forslag-${id}`));

  await first.goto(`${maya.url}${kontoplan()}`);
  await first.click(`#forslag-${id}-avvisa`);
  await until('beskedet visas inte', async () => (await besked(first)) === 'Förslaget från Claude Code (maya) är avvisat. Inget har ändrats.');
  assert.deepEqual(await senaste(first), { id: `beslutat-${id}`, rubrik: 'Claude Code (maya)', status: 'Avvisat', check: false });
  assert.deepEqual(fil('SELECT namn FROM konto WHERE nummer = 6960').map(r => r.namn), ['Programvaror']);
});
