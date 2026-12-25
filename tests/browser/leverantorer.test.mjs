// Acceptanstesten 2–9 och 12–15 i spec 007, leverantörer, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra.

import assert from 'node:assert/strict';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { after, before, test } from 'node:test';

import { oauthClient, startBrowser, startMaya, until } from './cdp.mjs';

let maya, first;
// En AI-klient med scope `read propose`, i stället för Claude Code.
let claude, access;
// Exempelbolaget AB.
let exempelId;

before(async () => {
  maya = await startMaya();
  first = await startBrowser();
  await createAccount(first, maya.firstLink(), 'Anna Andersson', 'anna@example.se');
  exempelId = await register(first, '556677-8899', 'Exempelbolaget AB');
});

after(async () => {
  await claude?.close();
  await first?.close();
  await maya?.stop();
});

const SUBMIT = '.app-leverantor-form button[type=submit]';

const leverantorer = rest => `/foretag/${exempelId}/leverantorer${rest ?? ''}`;
const value = (page, selector) => page.eval(`document.querySelector(${JSON.stringify(selector)}).value`);
const visible = (page, selector) => page.eval(`document.querySelector(${JSON.stringify(selector)}).offsetParent !== null`);
/** Felen under fälten, i sidans ordning. */
const errors = page => page.eval('[...document.querySelectorAll(".m-field__error")].map(e => e.textContent.trim())');
/** Sammanfattningen av felen, eller null. */
const summary = page => page.eval('document.querySelector(".m-notice--danger")?.textContent.trim() ?? null');
/** Beskedet överst på sidan, eller null. */
const notice = page => page.eval('document.querySelector(".m-notice")?.innerText.replace(/\\s+/g, " ").trim() ?? null');
/** Raderna i kortet Betalning: betalkontot, "Förvalt" och knapparnas aria-label. */
const konton = page => page.eval(`[...document.querySelectorAll(".m-table--card tbody tr")].map(tr => [
  tr.querySelector("th").innerText.replace(/\\s+/g, " ").trim(), tr.querySelector(".m-chip")?.textContent ?? "",
  ...[...tr.querySelectorAll("button")].map(b => b.getAttribute("aria-label"))])`);
/** Historiken: händelsernas rader och vem. */
const historik = page => page.eval(`[...document.querySelectorAll('table[aria-labelledby="historik-heading"] tbody tr')].map(tr => [
  [...tr.children[1].querySelectorAll("div")].map(d => d.textContent).join("\\n"), tr.children[2].textContent])`);
/** Raderna i listan: cellernas text. */
const rows = page => page.eval('[...document.querySelectorAll(".app-leverantor-table tbody tr")].map(tr => [...tr.children].map(c => c.innerText.replace(/\\s+/g, " ").trim()))');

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

async function replace(page, selector, text) {
  await page.eval(`document.querySelector(${JSON.stringify(selector)}).value = ''`);
  await page.fill(selector, text);
}

/** Väljer i en lista, som en användare gör. */
const choose = (page, selector, value) => page.eval(`(() => {
  const select = document.querySelector(${JSON.stringify(selector)});
  select.value = ${JSON.stringify(value)};
  select.dispatchEvent(new Event('input', { bubbles: true }));
  select.dispatchEvent(new Event('change', { bubbles: true }));
})()`);

/** Skickar formuläret och väntar på sidan som svaret ger. */
async function submit(page, button = SUBMIT) {
  await page.eval('window.skickad = true');
  await page.click(button);
  await until('sidan laddades inte om', () => page.eval('window.skickad === undefined'));
  await page.hydrated();
}

test('A2: från kortet till formuläret', async () => {
  await first.goto(`${maya.url}/foretag/${exempelId}`);
  assert.equal(await first.text('#leverantorer-heading'), 'Leverantörer');
  assert.equal(await first.text('.app-leverantorer-card p'), 'Företaget har inga leverantörer i Maya än.');
  // Kortet står under "Kontoplan".
  assert.ok(await first.eval('document.querySelector(".app-kontoplan-card").compareDocumentPosition(document.querySelector(".app-leverantorer-card")) & Node.DOCUMENT_POSITION_FOLLOWING'));
  assert.equal(await first.text('.app-leverantorer-card a.m-button'), 'Registrera leverantör');
  await first.click('.app-leverantorer-card a.m-button');
  await first.waitForPath(leverantorer('/ny'));
  assert.equal(await first.text('h1'), 'Registrera leverantör');
  assert.equal(await first.eval('document.title'), 'Registrera leverantör – Maya');
  assert.equal(await value(first, '#land'), 'SE');
  assert.equal(await first.eval('document.querySelector("#land").selectedOptions[0].textContent'), 'Sverige');
  assert.equal(await first.eval('document.querySelector("#land").options.length'), 250);
  assert.deepEqual(await first.eval('[...document.querySelectorAll("form fieldset > legend")].map(e => e.textContent)'), ['Leverantör', 'Betalning', 'Kontakt']);

  // Clearingnummer visas bara för bankkonto och BIC bara för IBAN (W105). Det som är dolt skickas inte.
  for (const [sort, clearingnummer, bic] of [['', false, false], ['bankkonto', true, false], ['iban', false, true], ['bankgiro', false, false]]) {
    await choose(first, '#sort', sort);
    await until(`fälten för "${sort}"`, async () => (await visible(first, '#clearingnummer')) === clearingnummer && (await visible(first, '#bic')) === bic);
    assert.deepEqual(await first.eval('["clearingnummer", "bic"].map(id => document.getElementById(id).disabled)'), [!clearingnummer, !bic], sort);
  }
});

test('A3: två nummer med fel kontrollsiffra', async () => {
  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', 'Kontorsgrossisten AB');
  await first.fill('#organisationsnummer', '556677-8898');
  await choose(first, '#sort', 'bankgiro');
  await first.fill('#nummer', '991-2345');
  await submit(first);

  assert.equal(await first.path(), leverantorer('/ny'));
  assert.deepEqual(await errors(first), [
    'Organisationsnumret stämmer inte. Kontrollera siffrorna mot fakturan.',
    'Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan.',
  ]);
  assert.equal(await summary(first), 'Två uppgifter behöver rättas: Organisationsnummer och Betalkontots nummer.');
  // Sammanfattningen står över den första gruppen.
  assert.ok(await first.eval('document.querySelector(".m-notice--danger").compareDocumentPosition(document.querySelector("fieldset")) & Node.DOCUMENT_POSITION_FOLLOWING'));
  assert.equal(await first.focused(), 'organisationsnummer');
  assert.deepEqual(await first.eval('["namn", "land", "organisationsnummer", "sort", "nummer"].map(id => document.getElementById(id).value)'),
    ['Kontorsgrossisten AB', 'SE', '556677-8898', 'bankgiro', '991-2345']);
  // Länken flyttar fokus till sitt fält, med och utan mus.
  await first.click('.m-notice--danger a[href="#nummer"]');
  await until('fokus står inte på numret', async () => (await first.focused()) === 'nummer');
  await first.eval('document.querySelector(".m-notice--danger a").focus()');
  await first.key('Enter');
  await until('fokus står inte på organisationsnumret', async () => (await first.focused()) === 'organisationsnummer');

  await first.goto(`${maya.url}${leverantorer()}`);
  assert.equal(await first.text('.m-page > .m-card p'), 'Företaget har inga leverantörer i Maya än. Registrera den första för att ha den på plats när leverantörsfakturor kommer i en senare version av Maya.');
});

test('A4: leverantören registreras', async () => {
  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', 'Kontorsgrossisten AB');
  await first.fill('#organisationsnummer', '556677-8898');
  await choose(first, '#sort', 'bankgiro');
  await first.fill('#nummer', '991-2345');
  await submit(first);
  await replace(first, '#organisationsnummer', '556677-8899');
  await replace(first, '#nummer', '991-2346');
  await first.fill('#momsregistreringsnummer', 'se 556677-8899 01');
  await first.fill('#betalningsvillkor', '30');
  await first.click(SUBMIT);
  await first.waitForPath(leverantorer('/1'));
  assert.equal(await notice(first), 'Kontorsgrossisten AB är registrerad som leverantör 1. Registrera en leverantör till');
  await until('rubriken har inte fokus', async () => (await first.focused()) === 'page-heading');
  assert.equal(await first.text('h1'), 'Kontorsgrossisten AB');
  assert.equal(await first.eval('document.title'), 'Leverantör 1 Kontorsgrossisten AB – Maya');
  assert.deepEqual(await first.eval('[...document.querySelectorAll(".m-form-groups dd")].map(e => e.innerText.trim())'), ['Sverige', '556677-8899', 'SE556677889901', '30 dagar']);
  assert.deepEqual(await konton(first), [['Bankgiro 991-2346', 'Förvalt', 'Ta bort bankgiro 991-2346']]);

  await first.goto(`${maya.url}${leverantorer()}`);
  assert.equal(await first.eval('document.title'), 'Leverantörer – Exempelbolaget AB – Maya');
  assert.equal(await first.text('#leverantorer-status'), 'Visar 1 leverantör');
  assert.deepEqual(await rows(first), [['Kontorsgrossisten AB Leverantör 1', '556677-8899', 'Bankgiro 991-2346', '']]);
  // "Visa inaktiva" skickar sökningen själv (W87).
  await first.click('#inaktiva');
  await first.waitForPath(leverantorer('?inaktiva=1'));
  await first.fill('#sok', '991-2346');
  await first.key('Enter');
  await first.waitForPath(leverantorer('?sok=991-2346&inaktiva=1'));
  await until('sökningen är inte klar', async () => (await first.text('#leverantorer-status')) === 'Visar 1 leverantör Rensa sökningen');
  await first.click('#leverantorer-status a');
  await first.waitForPath(leverantorer('?inaktiva=1'));
  await until('sökningen är inte tömd', async () => (await value(first, '#sok')) === '');
});

test('A5: ett bankgiro byts', async () => {
  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', 'Molnbolaget GmbH');
  await choose(first, '#land', 'DE');
  await choose(first, '#sort', 'iban');
  await first.fill('#nummer', 'DE89 3704 0044 0532 0130 00');
  await first.click(SUBMIT);
  await first.waitForPath(leverantorer('/2'));
  await first.goto(`${maya.url}${leverantorer()}`);
  assert.equal((await rows(first))[1][2], 'IBAN DE89 3704 0044 0532 0130 00');

  await first.click('.app-leverantor-table a[href$="/leverantorer/1"]');
  await first.waitForPath(leverantorer('/1'));
  await until('leverantörens sida visas inte', async () => (await first.text('h1')) === 'Kontorsgrossisten AB');
  await first.click('.app-betalkonto-add');
  await first.waitForPath(leverantorer('/1/betalkonto'));
  await until('formuläret visas inte', () => first.eval('!!document.querySelector("#sort")'));
  // Med JavaScript syns bara fälten för sorten (W105).
  await until('fälten är inte dolda', async () => !(await visible(first, '#clearingnummer')) && !(await visible(first, '#bic')));
  await choose(first, '#sort', 'bankgiro');
  await first.fill('#nummer', '5555-5551');
  await submit(first, '.app-org-form button[type=submit]');
  assert.equal(await first.path(), leverantorer('/1'));
  assert.equal(await notice(first), 'Betalkonto tillagt: bankgiro 5555-5551.');
  assert.deepEqual(await konton(first), [
    ['Bankgiro 991-2346', 'Förvalt'],
    ['Bankgiro 5555-5551', '', 'Gör till förvalt: bankgiro 5555-5551', 'Ta bort bankgiro 5555-5551'],
  ]);

  await submit(first, '[aria-label="Gör till förvalt: bankgiro 5555-5551"]');
  assert.equal(await notice(first), 'Förvalt betalkonto ändrat från bankgiro 991-2346 till bankgiro 5555-5551.');
  await submit(first, '[aria-label="Ta bort bankgiro 991-2346"]');
  assert.equal(await notice(first), 'Betalkonto borttaget: bankgiro 991-2346.');
  assert.deepEqual(await konton(first), [['Bankgiro 5555-5551', 'Förvalt', 'Ta bort bankgiro 5555-5551']]);
  assert.deepEqual(await historik(first), [
    ['Betalkonto borttaget: bankgiro 991-2346', 'Anna Andersson'],
    ['Förvalt betalkonto ändrat från bankgiro 991-2346 till bankgiro 5555-5551', 'Anna Andersson'],
    ['Betalkonto tillagt: bankgiro 5555-5551', 'Anna Andersson'],
    ['Registrerad', 'Anna Andersson'],
  ]);

  await first.click('.app-back');
  await first.waitForPath(leverantorer());
  await until('listan visas inte', async () => (await rows(first)).length === 2);
});

test('A6: organisationsnumret finns redan', async () => {
  await first.click('.app-page-head a.m-button');
  await first.waitForPath(leverantorer('/ny'));
  await first.fill('#namn', 'Kontorsgrossisten i Umeå');
  await first.fill('#organisationsnummer', '5566778899');
  await submit(first);
  assert.deepEqual(await errors(first), ['Kontorsgrossisten AB har redan det organisationsnumret. Öppna leverantören']);
  assert.equal(await summary(first), null);
  assert.equal(await first.focused(), 'organisationsnummer');
  assert.equal(await first.eval('document.querySelector("#organisationsnummer-error a").getAttribute("href")'), leverantorer('/1'));
  assert.deepEqual(first.errors, []);
});

/** "Ändra leverantör" i en annan flik: hämtar formuläret, byter ett fält och sparar. */
const otherTab = (page, path, field, value) => page.eval(`(async () => {
  const html = await (await fetch(${JSON.stringify(path)})).text();
  const form = new DOMParser().parseFromString(html, 'text/html').querySelector('.app-leverantor-form');
  const data = new URLSearchParams([...form.querySelectorAll('[name]')].map(e => [e.name, e.value]));
  data.set(${JSON.stringify(field)}, ${JSON.stringify(value)});
  const response = await fetch(form.getAttribute('action'), { method: 'POST', body: data });
  return [response.status, new URL(response.url).pathname];
})()`);

/** Öppnar `path` i en egen flik i samma webbläsare och fönsterprofil, och väntar tills den är hydrerad. */
async function openTab(page, path) {
  await page.send('Runtime.evaluate', { expression: `window.flik = window.open(${JSON.stringify(path)}); null`, userGesture: true });
  assert.ok(await page.eval('!!window.flik'), 'fliken öppnades inte');
  await until('den andra fliken hydrerades inte', () => page.eval('window.flik.location.href !== "about:blank" && window.flik.document.documentElement.hasAttribute("data-hydrated")'));
}

test('A7: samma leverantör i två flikar', async () => {
  await first.goto(`${maya.url}${leverantorer('/1')}`);
  await first.click('.app-page-head a.m-button--primary');
  await first.waitForPath(leverantorer('/1/andra'));
  await until('formuläret visas inte', () => first.eval('!!document.querySelector("#namn")'));
  assert.equal(await first.text('h1'), 'Ändra leverantör');
  // Båda flikarna är öppna innan någon av dem sparas.
  await openTab(first, leverantorer('/1/andra'));
  assert.equal(await first.eval('flik.document.querySelector("#betalningsvillkor").value'), '30');
  await first.eval(`(() => {
    const field = flik.document.querySelector('#betalningsvillkor');
    field.value = '45';
    field.dispatchEvent(new flik.Event('input', { bubbles: true }));
    flik.document.querySelector(${JSON.stringify(SUBMIT)}).click();
  })()`);
  await until('den andra fliken sparades inte', () => first.eval(`flik.location.pathname === ${JSON.stringify(leverantorer('/1'))} && flik.document.readyState === "complete"`));
  assert.equal(await first.eval('flik.document.querySelector(".m-notice").innerText.trim()'), 'Leverantören är sparad. Betalningsvillkor ändrat från 30 till 45 dagar.');
  await first.eval('flik.close()');

  await replace(first, '#namn', 'Kontorsgrossisten Sverige AB');
  await submit(first);
  assert.equal(await first.path(), leverantorer('/1/andra'));
  assert.equal(await summary(first), 'Du ändrade leverantören i ett annat fönster medan du hade sidan öppen, så inget sparades. Ett fält är märkt nedan. Kontrollera det och spara igen.');
  assert.equal(await value(first, '#betalningsvillkor'), '45');
  assert.equal(await first.text('#betalningsvillkor-andrat'), 'Ändrat av Anna Andersson från 30 till 45 medan du hade sidan öppen. Fältet har det sparade värdet.');
  assert.equal(await value(first, '#namn'), 'Kontorsgrossisten Sverige AB');
  assert.equal(await first.focused(), 'betalningsvillkor');

  await submit(first);
  assert.equal(await first.path(), leverantorer('/1'));
  assert.equal(await notice(first), 'Leverantören är sparad. Namn ändrat från "Kontorsgrossisten AB" till "Kontorsgrossisten Sverige AB".');
  assert.deepEqual((await historik(first)).slice(0, 2).map(([text]) => text), [
    'Namn ändrat från "Kontorsgrossisten AB" till "Kontorsgrossisten Sverige AB"',
    'Betalningsvillkor ändrat från 30 till 45 dagar',
  ]);
});

test('A8: en inaktiv leverantör', async () => {
  await first.goto(`${maya.url}${leverantorer('/2')}`);
  await submit(first, 'button[value=inaktivera]');
  assert.equal(await notice(first), 'Molnbolaget GmbH är inaktiverad. Den visas när du väljer Visa inaktiva.');
  assert.equal(await first.text('.app-page-head .m-chip'), 'Inaktiv');
  await first.goto(`${maya.url}${leverantorer('?sok=moln')}`);
  assert.equal(await first.text('.app-konto-empty p'), 'Inga leverantörer matchar sökningen. Visa alla leverantörer');
  await first.click('#inaktiva');
  await first.waitForPath(leverantorer('?sok=moln&inaktiva=1'));
  await until('leverantören visas inte', async () => (await rows(first)).length === 1);
  assert.deepEqual(await rows(first), [['Molnbolaget GmbH Leverantör 2 · Tyskland', '–', 'IBAN DE89 3704 0044 0532 0130 00', 'Inaktiv']]);
});

test('A9: en leverantör tas bort', async () => {
  await first.goto(`${maya.url}${leverantorer('/2')}`);
  await first.click('.app-leverantor-actions a');
  await first.waitForPath(leverantorer('/2/ta-bort'));
  await until('bekräftelsen visas inte', async () => (await first.text('h1')) === 'Ta bort Molnbolaget GmbH?');
  assert.match(await first.text('.m-page .m-card'), /Uppgifterna och historiken raderas och går inte att få tillbaka\./);
  // "Avbryt" leder tillbaka.
  await first.click('.m-page .m-card a');
  await first.waitForPath(leverantorer('/2'));
  await until('leverantörens sida visas inte', async () => (await first.text('h1')) === 'Molnbolaget GmbH');
  await first.click('.app-leverantor-actions a');
  await first.waitForPath(leverantorer('/2/ta-bort'));
  await until('bekräftelsen visas inte', async () => (await first.text('h1')) === 'Ta bort Molnbolaget GmbH?');
  await submit(first, '.m-page .m-card button');
  assert.equal(await first.path(), leverantorer());
  assert.equal(await notice(first), 'Molnbolaget GmbH är borttagen.');
  assert.equal((await rows(first)).length, 1);

  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', 'Åkes Bygg AB');
  await first.click(SUBMIT);
  await first.waitForPath(leverantorer('/3'));
  assert.equal(await first.eval(`fetch(${JSON.stringify(leverantorer('/2'))}).then(r => r.status)`), 404);
});

test('namnet står tecken för tecken i titeln', async () => {
  const namn = '</title><script>alert(1)</script> & Co';
  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', namn);
  await first.click(SUBMIT);
  await first.waitForPath(leverantorer('/4'));
  const pages = [
    [leverantorer('/4'), `Leverantör 4 ${namn} – Maya`],
    [leverantorer('/4/andra'), `Ändra leverantör 4 ${namn} – Maya`],
    [leverantorer('/4/ta-bort'), `Ta bort ${namn}? – Maya`],
  ];
  for (const [path, title] of pages) {
    await first.goto(`${maya.url}${path}`);
    assert.equal(await first.eval('document.title'), title);
  }
  // Också när titeln sätts i webbläsaren, efter ett sidbyte.
  await first.click('.app-back');
  await until('titeln blev inte leverantörens', async () => (await first.eval('document.title')) === pages[0][1]);
  await first.javascript(false);
  try {
    for (const [path, title] of pages) {
      await first.send('Page.navigate', { url: `${maya.url}${path}` });
      await first.waitForLoad(path);
      assert.equal(await first.eval('document.title'), title);
    }
  } finally {
    await first.javascript(true);
  }
  assert.deepEqual(first.errors, []);
});

/** Ger klienten i testet tillgång med passkeyn, och anropar propose_leverantor. */
async function propose(args) {
  if (!access) {
    claude = await oauthClient(maya, { name: 'Claude Code (maya)' });
    assert.equal(claude.scope, 'read propose');
    await first.goto(claude.start());
    await first.click('.app-grant__buttons .m-button--primary');
    access = (await claude.exchange((await claude.answer()).code)).access_token;
  }
  const saved = await claude.callTool(access, 'propose_leverantor', { organisation_id: exempelId, ...args });
  assert.equal(saved.status, 200);
  return saved;
}
/** Ett förslag som sparas. Svarar med id:t. */
async function proposed(args) {
  const saved = await propose(args);
  assert.equal(saved.isError, false, saved.text);
  assert.equal(saved.structured.status, 'vantar');
  return saved.structured.id;
}
/** Raderna i ett förslags tabell. */
const uppgifter = (page, selector) => page.eval(`[...document.querySelectorAll(${JSON.stringify(selector)} + " tbody tr")].map(tr => [...tr.children].map(c => c.innerText.replace(/\\s+/g, " ").trim()))`);
/** Ett beslutat förslag: statusen och texten på raden. */
const beslutat = (page, id) => page.eval(`(() => { const li = document.querySelector("#beslutat-${id}"); return [li.querySelector(".m-chip").textContent.trim(), li.innerText.replace(/\\s+/g, " ")]; })()`);
const fil = query => {
  const file = new DatabaseSync(join(maya.dataDir, 'org', `${exempelId}.db`));
  try { return file.prepare(query).all(); } finally { file.close(); }
};
const BETALNING = 'Förslaget ändrar vart pengar kan betalas. Jämför numret med fakturan, och kontakta leverantören på ett sätt du redan känner till om det är nytt.';

test('A13: godkänn och ångra ett förslag om en ny leverantör', async () => {
  const motivering = 'Snabbfrakt AB står på en faktura för frakt.';
  const id = await proposed({ motivering, namn: 'Snabbfrakt AB', land: 'SE', betalkonton: [{ typ: 'lagg_till', sort: 'bankgiro', nummer: '991-2346' }] });
  await first.goto(`${maya.url}${leverantorer()}`);
  assert.equal(await first.text('#forslag h2'), '1 förslag väntar på ditt godkännande');
  assert.equal(await first.text('#forslag > p'), 'Förslagen kommer från AI-klienter. Inget i leverantörsregistret ändras förrän du har godkänt.');
  assert.equal(await first.text(`#forslag-${id} h3`), 'Förslag från Claude Code (maya)');
  assert.match(await first.text(`#forslag-${id} .app-forslag__meta`), /^\d{4}-\d{2}-\d{2} \d{2}:\d{2} · genom din tillgång$/);
  assert.equal(await first.text(`#forslag-${id} blockquote`), motivering);
  assert.deepEqual(await uppgifter(first, `#forslag-${id}`), [['Namn', 'Snabbfrakt AB'], ['Land', 'Sverige'], ['Nytt betalkonto', 'Bankgiro 991-2346 Blir förvalt']]);
  assert.equal(await first.text(`#forslag-${id} .m-notice`), BETALNING);
  // Beskedet står över knapparna.
  assert.ok(await first.eval(`document.querySelector("#forslag-${id} .m-notice").compareDocumentPosition(document.querySelector("#forslag-${id}-godkann")) & Node.DOCUMENT_POSITION_FOLLOWING`));

  await submit(first, `#forslag-${id}-godkann`);
  assert.equal(await first.path(), leverantorer());
  assert.equal(await notice(first), 'Förslaget från Claude Code (maya) är godkänt. Snabbfrakt AB är registrerad som leverantör 5. Ångra');
  await until('fokus står inte på beskedet', async () => (await first.focused()) === 'forslag-besked');
  assert.equal(await first.eval('document.querySelector("#forslag")'), null);
  await first.click('.app-leverantor-table a[href$="/leverantorer/5"]');
  await first.waitForPath(leverantorer('/5'));
  await until('leverantörens sida visas inte', async () => (await first.text('h1')) === 'Snabbfrakt AB');
  assert.deepEqual(await historik(first), [['Registrerad', 'Anna Anderssonfrån förslag av Claude Code (maya)']]);
  assert.ok(fil(`SELECT count(*) AS n FROM leverantorforslag_falt WHERE forslag_id = ${id}`)[0].n >= 3);

  await first.click('.app-back');
  await first.waitForPath(leverantorer());
  await until('förslaget visas inte', () => first.eval(`!!document.querySelector("#beslutat-${id}-angra")`));
  assert.match((await beslutat(first, id))[1], /Ångra tar bort leverantören\./);
  await submit(first, `#beslutat-${id}-angra`);
  assert.equal(await notice(first), 'Förslaget från Claude Code (maya) är ångrat.');
  const [status, text] = await beslutat(first, id);
  assert.equal(status, 'Ångrat');
  assert.match(text, /Uppgifterna är raderade\./);
  assert.equal(await first.eval(`fetch(${JSON.stringify(leverantorer('/5'))}).then(r => r.status)`), 404);
  assert.deepEqual(fil(`SELECT * FROM leverantorforslag_falt WHERE forslag_id = ${id}`), []);
});

test('A14: ett förslag som inte längre går att godkänna', async () => {
  const id = await proposed({ motivering: 'Fakturan har 60 dagar.', nummer: 1, betalningsvillkor: '60' });
  assert.deepEqual(await otherTab(first, leverantorer('/1/andra'), 'betalningsvillkor', '20'), [200, leverantorer('/1')]);

  // Leverantören går inte att ta bort, och länken leder till förslagets kort.
  await first.goto(`${maya.url}${leverantorer('/1')}`);
  assert.equal(await notice(first), 'Ett förslag från Claude Code (maya) vill ändra leverantören. Visa förslaget');
  assert.equal(await first.eval('document.querySelector(\'a[href$="/ta-bort"]\')'), null);
  assert.match(await first.text('.app-konto-remove'), /Leverantören kan tas bort när förslaget är godkänt eller avvisat\./);
  await first.eval('window.scrollTo(0, 0)');
  await first.click('.m-notice a');
  await first.waitForPath(leverantorer());
  await until('förslaget syns inte', () => first.eval(`(() => { const r = document.querySelector("#forslag-${id}")?.getBoundingClientRect(); return !!r && r.top >= 0 && r.top < innerHeight / 2; })()`));
  await first.hydrated();

  assert.deepEqual(await uppgifter(first, `#forslag-${id}`), [['Betalningsvillkor', '20 dagar', '60 dagar']]);
  assert.equal(await first.text(`#forslag-${id}-hinder`), 'Förslaget går inte att godkänna: betalningsvillkoret har ändrats sedan förslaget skapades. Avvisa det och be programmet föreslå på nytt.');
  assert.deepEqual(await first.eval(`(() => { const b = document.querySelector("#forslag-${id}-godkann"); return [b.disabled, b.getAttribute("aria-describedby")]; })()`), [true, `forslag-${id}-hinder`]);
  assert.match((await rows(first)).find(rad => rad[0].includes('Leverantör 1 '))[0], /I ett förslag som väntar$/);
  await submit(first, `#forslag-${id}-avvisa`);
  assert.equal(await notice(first), 'Förslaget från Claude Code (maya) är avvisat. Inget har ändrats.');
  assert.equal((await beslutat(first, id))[0], 'Avvisat');
  assert.equal(fil('SELECT betalningsvillkor FROM leverantor WHERE nummer = 1')[0].betalningsvillkor, 20);
});

test('A15: dubbletter i förslag', async () => {
  await first.goto(`${maya.url}${leverantorer('/ny')}`);
  await first.fill('#namn', 'Anna Snickare');
  await first.fill('#organisationsnummer', '811218-9876');
  await first.click(SUBMIT);
  await first.waitForPath(leverantorer('/6'));

  const motivering = 'Från en faktura.';
  const nekat = await propose({ motivering, namn: 'Kontorsgrossen AB', land: 'SE', organisationsnummer: '556677-8899' });
  assert.equal(nekat.isError, true);
  assert.match(nekat.text, /^Förslaget är inte sparat\./);
  assert.match(nekat.text, /leverantör 1 .* har redan numret/);
  const sparat = await propose({ motivering, namn: 'Annas Snickeri', land: 'SE', organisationsnummer: '811218-9876' });
  assert.equal(sparat.isError, false, sparat.text);
  assert.doesNotMatch(JSON.stringify(sparat).replace(/[-\s]/g, ''), /811218|harredan|finnsredan/);

  const { id } = sparat.structured;
  await first.goto(`${maya.url}${leverantorer('#forslag')}`);
  assert.equal(await first.text('#forslag h2'), '1 förslag väntar på ditt godkännande');
  assert.equal(await first.text(`#forslag-${id}-hinder`), 'Förslaget går inte att godkänna: Anna Snickare har redan organisationsnumret. Avvisa det och be programmet föreslå på nytt.');
  assert.equal(await first.eval(`document.querySelector("#forslag-${id}-godkann").disabled`), true);
  assert.deepEqual(first.errors, []);
});

/** Elementet med fokus: id eller text, och om fokus syns med designsystemets ring. */
const focus = page => page.eval(`(() => {
  const e = document.activeElement, style = getComputedStyle(e);
  return { what: e.id || e.getAttribute("aria-label") || e.textContent.trim(), body: e === document.body, visible: style.outlineStyle === "solid" && style.outlineWidth === "2px" };
})()`);
/** Trycker på Tab tills fokus står på `what`, och kontrollerar att fokus syns och sidan inte rullar i sidled i varje steg. */
async function tabTo(page, what, most = 40) {
  for (let i = 0; i < most; i++) {
    await page.key('Tab');
    const f = await focus(page);
    assert.ok(await page.eval('document.documentElement.scrollWidth <= innerWidth'), `sidan rullar i sidled vid ${f.what}`);
    // Body får fokus en gång när sidan börjar om, och då finns ingen ring att se.
    if (!f.body) assert.ok(f.visible, `fokus syns inte på ${f.what}`);
    if (f.what === what) return;
  }
  throw new Error(`fokus kom aldrig till ${what}`);
}
const type = (page, text) => page.send('Input.insertText', { text });

test('A12: utan JavaScript, 320 px och tangentbordet', async () => {
  const open = async path => {
    await first.send('Page.navigate', { url: `${maya.url}${path}` });
    await first.waitForLoad(path);
  };
  /** Klickar och väntar på nästa sida, som kan ha samma adress. */
  const press = async (selector, path) => {
    await first.eval('document.body.dataset.gammal = "1"');
    await first.click(selector);
    await until('sidan laddades inte om', () => first.eval('!!document.body && document.body.dataset.gammal === undefined'));
    await first.waitForLoad(path);
  };
  await first.javascript(false);
  try {
    // Punkt 3.
    await open(leverantorer('/ny'));
    assert.equal(await first.eval('document.documentElement.hasAttribute("data-hydrated")'), false);
    assert.ok(await visible(first, '#clearingnummer') && await visible(first, '#bic'), 'alla fält syns utan JavaScript');
    await first.fill('#namn', 'Papperslagret AB');
    await first.fill('#organisationsnummer', '556677-1231');
    await first.eval('document.querySelector("#sort").value = "bankgiro"');
    await first.fill('#nummer', '991-2345');
    await press(SUBMIT, leverantorer('/ny'));
    assert.deepEqual(await errors(first), [
      'Organisationsnumret stämmer inte. Kontrollera siffrorna mot fakturan.',
      'Bankgironumret stämmer inte. Kontrollera siffrorna mot fakturan.',
    ]);
    assert.equal(await summary(first), 'Två uppgifter behöver rättas: Organisationsnummer och Betalkontots nummer.');
    assert.equal(await first.focused(), 'organisationsnummer');
    assert.deepEqual(await first.eval('["namn", "land", "organisationsnummer", "sort", "nummer"].map(id => document.getElementById(id).value)'),
      ['Papperslagret AB', 'SE', '556677-1231', 'bankgiro', '991-2345']);
    assert.deepEqual(fil("SELECT * FROM leverantor WHERE namn = 'Papperslagret AB'"), []);

    // Punkt 4.
    await first.eval('["organisationsnummer", "nummer"].forEach(id => { document.getElementById(id).value = ""; })');
    await first.fill('#organisationsnummer', '556677-1233');
    await first.fill('#nummer', '991-2346');
    await first.fill('#momsregistreringsnummer', 'se 556677-1233 01');
    await first.fill('#betalningsvillkor', '30');
    await press(SUBMIT, leverantorer('/7'));
    assert.equal(await notice(first), 'Papperslagret AB är registrerad som leverantör 7. Registrera en leverantör till');
    assert.deepEqual(await first.eval('[...document.querySelectorAll(".m-form-groups dd")].map(e => e.innerText.trim())'), ['Sverige', '556677-1233', 'SE556677123301', '30 dagar']);
    assert.deepEqual(await konton(first), [['Bankgiro 991-2346', 'Förvalt', 'Ta bort bankgiro 991-2346']]);

    // Punkt 7. Den andra fliken är samma formulär, skickat med webbläsarens session.
    await press('.app-page-head a.m-button--primary', leverantorer('/7/andra'));
    const fields = await first.eval(`[...document.querySelectorAll('.app-leverantor-form [name]')].map(e => [e.name, e.value])`);
    const { cookies } = await first.send('Network.getCookies', { urls: [maya.url] });
    const other = await fetch(`${maya.url}${leverantorer('/7/andra')}`, {
      method: 'POST',
      redirect: 'manual',
      headers: { origin: maya.url, cookie: cookies.map(c => `${c.name}=${c.value}`).join('; '), 'content-type': 'application/x-www-form-urlencoded' },
      body: new URLSearchParams({ ...Object.fromEntries(fields), betalningsvillkor: '45' }).toString(),
    });
    assert.deepEqual([other.status, other.headers.get('location')], [303, leverantorer('/7')]);
    await first.eval('document.querySelector("#namn").value = ""');
    await first.fill('#namn', 'Papperslagret Sverige AB');
    await press(SUBMIT, leverantorer('/7/andra'));
    assert.equal(await summary(first), 'Du ändrade leverantören i ett annat fönster medan du hade sidan öppen, så inget sparades. Ett fält är märkt nedan. Kontrollera det och spara igen.');
    assert.equal(await value(first, '#betalningsvillkor'), '45');
    assert.equal(await first.text('#betalningsvillkor-andrat'), 'Ändrat av Anna Andersson från 30 till 45 medan du hade sidan öppen. Fältet har det sparade värdet.');
    assert.equal(await value(first, '#namn'), 'Papperslagret Sverige AB');
    await press(SUBMIT, leverantorer('/7'));
    assert.deepEqual((await historik(first)).map(([text]) => text), [
      'Namn ändrat från "Papperslagret AB" till "Papperslagret Sverige AB"',
      'Betalningsvillkor ändrat från 30 till 45 dagar',
      'Registrerad',
    ]);

    // Punkt 9.
    await press('.app-leverantor-actions a', leverantorer('/7/ta-bort'));
    assert.equal(await first.text('h1'), 'Ta bort Papperslagret Sverige AB?');
    assert.match(await first.text('.m-page .m-card'), /Uppgifterna och historiken raderas och går inte att få tillbaka\./);
    await press('.m-page .m-card button', leverantorer());
    assert.equal(await notice(first), 'Papperslagret Sverige AB är borttagen.');
    await open(leverantorer('/ny'));
    await first.fill('#namn', 'Nya Papperslagret AB');
    await press(SUBMIT, leverantorer('/8'));
    await open(leverantorer('/7'));
    assert.equal(await first.text('h1'), 'Sidan finns inte');
  } finally {
    await first.javascript(true);
  }

  // Listan och formuläret i 320 px med bara tangentbordet.
  await first.setWidth(320);
  try {
    await first.goto(`${maya.url}${leverantorer()}`);
    await tabTo(first, 'sok');
    await type(first, 'nya papp');
    await first.key('Enter');
    await first.waitForPath(leverantorer('?sok=nya+papp'));
    await until('sökningen är inte klar', async () => (await rows(first)).length === 1);
    await tabTo(first, 'Nya Papperslagret AB');
    await first.goto(`${maya.url}${leverantorer()}`);
    await tabTo(first, 'Registrera leverantör');
    await first.key('Enter');
    await first.waitForPath(leverantorer('/ny'));
    await until('formuläret visas inte', () => first.eval('!!document.querySelector("#namn")'));
    await tabTo(first, 'namn');
    await type(first, 'Tangentbordet AB');
    for (const id of ['land', 'organisationsnummer', 'momsregistreringsnummer', 'betalningsvillkor', 'sort', 'nummer', 'epost', 'adress', 'postnummer', 'ort']) {
      await tabTo(first, id, 1);
    }
    await tabTo(first, 'Registrera leverantör', 1);
    await first.key('Enter');
    await first.waitForPath(leverantorer('/9'));
    assert.equal(await first.text('h1'), 'Tangentbordet AB');
    assert.ok(await first.eval('document.documentElement.scrollWidth <= innerWidth'));
  } finally {
    await first.setWidth(1280);
  }
  assert.deepEqual(first.errors, []);
});
