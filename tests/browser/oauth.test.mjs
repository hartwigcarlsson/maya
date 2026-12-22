// Spec 004: inloggning för MCP med OAuth2, i Chromium.
//
//   cargo leptos build && node --test 'tests/browser/*.test.mjs'
//
// Kontot skapas med en riktig passkey i Chromiums virtuella authenticator.

import assert from 'node:assert/strict';
import { after, before, test } from 'node:test';

import { startBrowser, startMaya, until } from './cdp.mjs';

let maya, browser, device;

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
});

after(async () => {
  await browser?.close();
  await maya?.stop();
});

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
