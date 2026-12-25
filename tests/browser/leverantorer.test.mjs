// Acceptanstesten 2–4 och 6 i spec 007, leverantörer, som regressionstester.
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
async function submit(page) {
  await page.eval('window.skickad = true');
  await page.click(SUBMIT);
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
