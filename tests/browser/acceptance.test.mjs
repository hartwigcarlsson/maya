// Acceptanstesten i spec 002 som syns i webbläsaren, som regressionstester.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Testerna körs i ordning mot samma server, som genomgången i specen: varje test bygger på
// det förra. AT1, AT11 och AT16 finns i crates/maya-server/tests. AT13 finns i session.test.mjs,
// eftersom det startar om webbläsaren.

import assert from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, test as nodeTest } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

let maya, first, second, third;
// Authenticatorerna i det första fönstret.
let deviceA, deviceB;
// Authenticatorn i det tredje fönstret.
let deviceC;
// Passkeyn från AT3, med nyckeln, så att den går att flytta mellan authenticatorer.
let credentialA;

before(async () => {
  maya = await startMaya();
  // Tre fönster med var sin profil: det första, ett privat och en annan enhet.
  [first, second, third] = await Promise.all([startBrowser(), startBrowser(), startBrowser()]);
});

after(async () => {
  for (const browser of [first, second, third]) await browser?.close();
  await maya?.stop();
});

const notice = page => page.text('.m-notice');

// Med FILM_DIR satt spelar varje test in en film eller tar en skärmdump av det första
// fönstret som testet använder, som bevis i planen. Utan den körs testerna som vanligt.
const filmDir = process.env.FILM_DIR;
const SCREENSHOTS = new Set(['AT2', 'AT4', 'AT15']);
const pageFor = { AT4: () => second, AT10: () => third, AT14: () => third, AT15: () => third, AT12: () => third };
// AT15 tar skärmdumpen av /konto. De andra två sidorna i 360 px står i testets utdata.

function test(name, fn) {
  const id = name.split(':')[0];
  return nodeTest(name, async () => {
    if (!filmDir || !id.startsWith('AT')) return fn();
    const name = id.toLowerCase();
    if (SCREENSHOTS.has(id)) {
      try { await fn(); } finally { await (pageFor[id] ?? (() => first))().screenshot(join(filmDir, `${name}.png`)); }
      return;
    }
    // AT9 spelar in båda fönstren: borttagningen i det första och utloggningen i det andra.
    const pages = id === 'AT9' ? [[first, name], [second, `${name}-andra`]] : [[(pageFor[id] ?? (() => first))(), name]];
    for (const [page] of pages) await page.startFilm();
    try {
      await fn();
    } finally {
      for (const [page, file] of pages) await page.stopFilm(join(filmDir, `${file}.webm`));
    }
  });
}

/** Trycker Tab tills `target`, ett id eller en text, har fokus. */
async function tabTo(page, target) {
  for (let i = 0; i < 30; i++) {
    await page.key('Tab');
    if ((await page.focused()) === target) return;
  }
  throw new Error(`Tab når inte ${target}, fokus är på ${await page.focused()}`);
}

test('AT2: 127.0.0.1 leder till localhost och skapa konto', async () => {
  await first.send('Page.navigate', { url: `http://127.0.0.1:${maya.port}/` });
  await first.waitForPath('/skapa-konto');
  assert.equal(await first.eval('location.origin'), maya.url);
  assert.match(await notice(first), /^Maya har inget konto ännu\./);
});

test('AT3: länken skapar kontot', async () => {
  deviceA = await first.authenticator();
  const link = maya.firstLink();
  const code = link.split('#')[1];
  await first.goto(link);
  // Koden är kontrollerad, ifylld och borta ur adressfältet.
  await until('formuläret för nytt konto visas inte', () => first.eval('!!document.querySelector("#name")'));
  assert.equal(await first.eval('location.hash'), '');
  assert.match(await first.text('.app-auth__code'), new RegExp(code));
  assert.equal(await first.focused(), 'name');

  await first.fill('#name', 'Anna Andersson');
  await first.fill('#email', 'anna@example.se');
  await first.click('#register');
  await first.waitForPath('/konto');
  assert.equal(
    await notice(first),
    'Kontot är skapat och du är inloggad. Lägg till en passkey på en enhet till, så kommer du in även om den här försvinner.',
  );
  assert.equal(await first.eval('document.querySelectorAll("tbody tr").length'), 1);
  assert.equal(await first.text('.m-avatar'), 'AA');
  assert.equal(await first.text('.app-nav__logout button'), 'Logga ut');
});

test('AT4: en använd kod gäller inte', async () => {
  await second.goto(`${maya.url}/skapa-konto`);
  await second.fill('#code', maya.firstLink().split('#')[1]);
  await second.click('button[type=submit]');
  await until('felet under fältet visas inte', () => second.text('#code-error'));
  assert.equal(
    await second.text('#code-error'),
    'Koden gäller inte. Den kan vara använd, för gammal eller felskriven. Be den som kör Maya om en ny.',
  );
  assert.equal(await second.eval('document.querySelector("#code").getAttribute("aria-invalid")'), 'true');
});

test('AT5: logga ut', async () => {
  await first.click('.app-nav__logout button');
  await first.waitForPath('/logga-in?utloggad');
  assert.equal(await notice(first), 'Du är utloggad.');
  await first.goto(`${maya.url}/`);
  await first.waitForPath('/logga-in?next=%2F');
});

test('AT6: avbruten inloggning', async () => {
  // Passkeyn från AT3 sparas, så att den går att använda igen i AT7.
  [credentialA] = await first.credentials(deviceA);
  await first.removeAuthenticator(deviceA);
  // En authenticator som inte svarar håller dialogen öppen.
  const waiting = await first.authenticator({ automaticPresenceSimulation: false });
  await first.click('button[type=submit]');
  await until('knappen väntar inte', async () => (await first.text('button[type=submit]')) === 'Väntar på passkey …');
  assert.equal(await first.eval('document.querySelector("button[type=submit]").disabled'), true);

  // En authenticator där användaren inte bekräftar ger samma svar som en avbruten dialog.
  await first.removeAuthenticator(waiting);
  await first.goto(`${maya.url}/logga-in?next=%2F`);
  const refusing = await first.authenticator({ isUserVerified: false });
  await first.click('button[type=submit]');
  await until('meddelandet visas inte', () => notice(first));
  assert.equal(await notice(first), 'Inloggningen avbröts. Inget har ändrats – försök igen när du vill.');
  assert.equal(await first.text('button[type=submit]'), 'Logga in med passkey');
  await first.removeAuthenticator(refusing);
});

test('AT7: inloggning utan e-postadress', async () => {
  // Passkeyn från AT3 läggs tillbaka på en ny authenticator.
  deviceA = await first.authenticator();
  await first.addCredential(deviceA, credentialA);
  assert.equal(await first.eval('!!document.querySelector("input[type=email]")'), false);
  await first.click('button[type=submit]');
  await first.waitForPath('/');
  assert.equal(await first.text('h1'), 'Systemstatus');
});

test('AT8: en andra passkey', async () => {
  await first.goto(`${maya.url}/konto`);
  await first.removeAuthenticator(deviceA);
  deviceB = await first.authenticator();
  await first.click('#add-passkey');
  await until('den nya raden syns inte', () => first.eval('document.querySelectorAll("tbody tr").length === 2'));
  assert.match(await notice(first), /^Passkeyn .+ är tillagd\.$/);
  assert.match(await first.text('tbody tr:first-child th'), /Används nu/);
  assert.equal(await first.eval('[...document.querySelectorAll(".app-remove")].every(b => !b.disabled)'), true);
});

test('AT9: borttagen passkey loggar ut det andra fönstret', async () => {
  // Det andra fönstret loggar in med passkey B.
  const [credentialB] = await first.credentials(deviceB);
  const deviceB2 = await second.authenticator();
  await second.addCredential(deviceB2, credentialB);
  await second.goto(`${maya.url}/logga-in`);
  await second.click('button[type=submit]');
  await second.waitForPath('/');

  // Det första fönstret tar bort den.
  await first.click('tbody tr:nth-child(2) .app-remove');
  await until('dialogen öppnas inte', () => first.eval('!!document.querySelector("[role=dialog]")'));
  await first.click('[role=dialog] .m-button--primary');
  await until('raden tas inte bort', () => first.eval('document.querySelectorAll("tbody tr").length === 1'));
  assert.match(await notice(first), /^Passkeyn .+ är borttagen\.$/);
  assert.equal(await first.eval('document.querySelector(".app-remove").disabled'), true);
  assert.equal(await first.text('#last-passkey'), 'Lägg till en passkey till innan du tar bort den här.');

  // Det andra fönstret är utloggat vid nästa anrop.
  await second.click('.status-card__refresh');
  await second.waitForPath('/logga-in?next=%2F');
  assert.equal(await notice(second), 'Du har loggats ut. Logga in igen för att fortsätta.');
});

test('AT10: ny passkey med kod', async () => {
  const link = maya.registrationCode('anna@example.se');
  deviceC = await third.authenticator();
  await third.goto(link);
  await until('rubriken Ny passkey visas inte', async () => (await third.text('h1')) === 'Ny passkey');
  assert.match(await third.text('.app-auth__user'), /Anna Andersson.*anna@example\.se/);
  await third.click('#register');
  await third.waitForPath('/konto');
  assert.match(await notice(third), /^Passkeyn .+ är tillagd och du är inloggad\.$/);
});

test('AT14: allt går med tangentbordet', async () => {
  // Logga ut, logga in och ta bort en passkey utan mus.
  await third.goto(`${maya.url}/`);
  await tabTo(third, 'Logga ut');
  await third.key('Enter');
  await third.waitForPath('/logga-in?utloggad');
  await tabTo(third, 'Logga in med passkey');
  await third.key('Enter');
  await third.waitForPath('/');
  await tabTo(third, 'AA');
  await third.key('Enter');
  await until('/konto öppnas inte', async () => (await third.path()) === '/konto');
  await until('tabellen visas inte', () => third.eval('document.querySelectorAll("tbody tr").length === 2'));
  const remove = await third.eval('document.querySelector("tbody tr:first-child .app-remove").id');
  await tabTo(third, remove);
  await third.key('Enter');
  await until('fokus är inte på Avbryt', async () => (await third.focused()) === 'dialog-cancel');
  await third.key('Escape');
  await until('dialogen stängs inte', async () => !(await third.eval('!!document.querySelector("[role=dialog]")')));
  await until('fokus går inte tillbaka', async () => (await third.focused()) === remove);
  await third.key('Enter');
  await until('dialogen öppnas inte igen', async () => (await third.focused()) === 'dialog-cancel');
  await third.key('Tab');
  await third.key('Enter');
  await until('raden tas inte bort', () => third.eval('document.querySelectorAll("tbody tr").length === 1'));
  await until('fokus är inte på Lägg till passkey', async () => (await third.focused()) === 'add-passkey');
});

test('AT15: 360 px bredd', async () => {
  // /konto med två passkeys, så att "Ta bort" är aktiv. Chromium har en inbyggd
  // authenticator åt gången.
  await third.removeAuthenticator(deviceC);
  deviceC = await third.authenticator();
  await third.click('#add-passkey');
  await until('den andra raden syns inte', () => third.eval('document.querySelectorAll("tbody tr").length === 2'));
  for (const [page, path] of [[second, '/logga-in'], [second, '/skapa-konto'], [third, '/konto']]) {
    await page.setWidth(360);
    await page.goto(`${maya.url}${path}`);
    assert.equal(await page.eval('document.documentElement.scrollWidth <= innerWidth'), true, path);
  }
  const visible = await third.eval(`[...document.querySelectorAll('.app-remove')].every(b => {
    const r = b.getBoundingClientRect();
    return r.width > 0 && r.left >= 0 && r.right <= innerWidth;
  })`);
  assert.equal(visible, true);
});

test('det tredje fönstret får full bredd igen', () => third.setWidth(1280));

test('AT12: raderad session upptäcks vid "Uppdatera"', async () => {
  await third.goto(`${maya.url}/`);
  maya.sql('DELETE FROM session');
  await third.click('.status-card__refresh');
  await third.waitForPath('/logga-in?next=%2F');
  assert.equal(await notice(third), 'Du har loggats ut. Logga in igen för att fortsätta.');
});

test('inga fel i sidornas konsol', () => {
  for (const page of [first, second, third]) assert.deepEqual(page.errors, []);
});

