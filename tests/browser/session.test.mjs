// AT13 i spec 002: den korta och den långa sessionen efter en omstart av webbläsaren.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Webbläsaren stängs och startas om med samma profil, så som en användare stänger och
// öppnar sin webbläsare. Utan "Håll mig inloggad" är cookien en session cookie, som
// försvinner vid omstarten. Med rutan ikryssad finns den kvar i profilen.

import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

let maya, browser, device, credential;
const profile = mkdtempSync(join(tmpdir(), 'maya-profil-'));

before(async () => {
  maya = await startMaya();
});

after(async () => {
  await browser?.close();
  await maya?.stop();
  rmSync(profile, { recursive: true, force: true });
});

/** Startar webbläsaren med profilen och passkeyn, som när användaren öppnar den igen. */
async function open() {
  browser = await startBrowser({ profile });
  device = await browser.authenticator();
  if (credential) await browser.addCredential(device, credential);
}

/**
 * Stänger webbläsaren helt och startar den igen. Den virtuella authenticatorn försvinner med
 * webbläsaren, så passkeyn sparas först med sin aktuella räknare. Med en gammal räknare
 * stoppar P6 inloggningen.
 */
async function restart() {
  [credential] = await browser.credentials(device);
  await browser.close();
  browser = null;
  await open();
}

/** Cookien maya_session som webbläsaren har, eller null. */
async function sessionCookie() {
  const { cookies } = await browser.send('Network.getCookies', { urls: [maya.url] });
  return cookies.find(c => c.name === 'maya_session') ?? null;
}

async function logIn(persistent) {
  await browser.goto(`${maya.url}/logga-in`);
  if (persistent) await browser.click('.m-check input');
  assert.equal(await browser.eval('document.querySelector(".m-check input").checked'), persistent);
  await browser.click('button[type=submit]');
  // Ett meddelande betyder att inloggningen nekades, och då står det i felet.
  const outcome = await until('inloggningen blev inte klar', async () => (await browser.path()) === '/' ? 'inloggad' : browser.text('.m-notice'));
  assert.equal(outcome, 'inloggad');
  await browser.hydrated();
}

test('AT13: utan rutan försvinner inloggningen när webbläsaren startas om', async () => {
  await open();
  await browser.goto(maya.firstLink());
  await until('formuläret för nytt konto visas inte', () => browser.eval('!!document.querySelector("#name")'));
  await browser.fill('#name', 'Anna Andersson');
  await browser.fill('#email', 'anna@example.se');
  await browser.click('#register');
  await browser.waitForPath('/konto');
  await browser.click('.app-nav__logout button');
  await browser.waitForPath('/logga-in?utloggad');

  await logIn(false);
  const cookie = await sessionCookie();
  assert.equal(cookie.session, true, 'cookien ska sakna Max-Age');

  await restart();
  assert.equal(await sessionCookie(), null);
  await browser.goto(`${maya.url}/`);
  await browser.waitForPath('/logga-in?next=%2F');
  console.log('Utan rutan: efter omstarten leder / till', await browser.path());
});

test('AT13: med rutan är användaren fortfarande inloggad efter omstarten', async () => {
  await logIn(true);
  const cookie = await sessionCookie();
  assert.equal(cookie.session, false);
  const days = (cookie.expires - Date.now() / 1000) / 86400;
  assert.ok(days > 29.9 && days <= 30, `cookien gäller i ${days} dagar`);

  await restart();
  assert.notEqual(await sessionCookie(), null);
  await browser.goto(`${maya.url}/`);
  assert.equal(await browser.path(), '/');
  assert.equal(await browser.text('h1'), 'Systemstatus');
  assert.equal(await browser.text('.m-avatar'), 'AA');
  console.log('Med rutan: efter omstarten visar / rubriken', await browser.text('h1'));
});
