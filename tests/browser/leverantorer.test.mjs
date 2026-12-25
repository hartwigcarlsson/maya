// Acceptanstesten 2–9 i spec 007, leverantörer, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra.

import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

let maya, first;
// Exempelbolaget AB.
let exempelId;

before(async () => {
  maya = await startMaya();
  first = await startBrowser();
  await createAccount(first, maya.firstLink(), 'Anna Andersson', 'anna@example.se');
  exempelId = await register(first, '556677-8899', 'Exempelbolaget AB');
});

after(async () => {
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

test('A7: samma leverantör i två flikar', async () => {
  await first.goto(`${maya.url}${leverantorer('/1')}`);
  await first.click('.app-page-head a.m-button--primary');
  await first.waitForPath(leverantorer('/1/andra'));
  await until('formuläret visas inte', () => first.eval('!!document.querySelector("#namn")'));
  assert.equal(await first.text('h1'), 'Ändra leverantör');
  assert.deepEqual(await otherTab(first, leverantorer('/1/andra'), 'betalningsvillkor', '45'), [200, leverantorer('/1')]);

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
