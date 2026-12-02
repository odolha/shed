// Takes the web app's screenshots for the docs (docs/images/web), against
// the mock nexus, in a headless Chrome of its own (tools/e2e/cdp.mjs): the
// overview, an AI tab and a terminal on a computer, a file that cannot be
// shown being downloaded, and the AI tab and a README in its View on a phone.
// Mock data only. Start the mock and the app first, from web/:
//   npm run mock & npm start
//   node ../tools/screenshots/web.mjs        (from the repository root: node tools/screenshots/web.mjs)
// APP=http://localhost:4200 is where the app is; OUT=docs/images/web where
// the pictures go; ONLY=download takes just that one.

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { Browser } from '../e2e/cdp.mjs';

const APP = process.env.APP ?? 'http://localhost:4200';
const OUT = process.env.OUT ?? join(import.meta.dirname, '../../docs/images/web');
const ONLY = process.env.ONLY;
const take = (name) => !ONLY || ONLY === name;

async function signedIn(name, { width, height, scale, mobile }) {
  const profile = mkdtempSync(join(tmpdir(), `shed-shots-${name}-`));
  const b = await Browser.launch(profile, { width, height });
  b.profile = profile;
  await b.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile });
  await b.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
  await b.goto(`${APP}/`);
  await b.waitFor('location.pathname === "/login" && document.querySelector("input[name=totp]")', 'the sign-in page');
  // The mock's account: any code but 000000.
  await b.type('input[name=username]', 'you');
  await b.type('input[name=password]', 'shed');
  await b.type('input[name=totp]', '123456');
  await b.click('button[type=submit]', null, 'Sign In');
  await b.waitFor(`document.body.innerText.includes('devbox')`, 'the overview');
  await sleep(2500);
  return b;
}

async function done(b) {
  await b.close();
  rmSync(b.profile, { recursive: true, force: true });
}

/** The project tab ("shed"), by its link in the overview. */
async function projectTab(b) {
  await b.goto(`${APP}/`);
  await b.waitFor(`document.querySelector('a[href*="/t/"]')`, 'the overview');
  const tabs = await b.eval(`[...document.querySelectorAll('a[href*="/t/"]')].map((a) => [a.getAttribute('href'), a.innerText.split(String.fromCharCode(10))[0]])`);
  const project = tabs.find(([, name]) => name === 'shed');
  if (!project) return false;
  await b.goto(`${APP}${project[0]}`);
  return true;
}

const desk = await signedIn('desk', { width: 1280, height: 800, scale: 1, mobile: false });
try {
  if (take('overview')) await desk.screenshot(`${OUT}/overview.png`);
  if (take('ai')) {
    await desk.click('*', 'claude', 'the AI tab');
    await desk.waitFor(`document.querySelector('shed-ai-tab')`, 'the AI tab');
    await sleep(4000);
    await desk.screenshot(`${OUT}/ai.png`);
  }
  if (take('terminal')) {
    await desk.click('*', 'shell', 'the terminal tab');
    await desk.waitFor(`document.querySelector('shed-terminal-view')`, 'the terminal');
    await sleep(2500);
    await desk.screenshot(`${OUT}/terminal.png`);
  }
  // A video that cannot be shown, being downloaded (kept in memory: no save
  // dialog here, and the browser saves nothing).
  if (take('download') && (await projectTab(desk))) {
    await desk.send('Browser.setDownloadBehavior', { behavior: 'deny' });
    await desk.eval('window.showSaveFilePicker = undefined');
    await desk.click('shed-file-tree .row-btn', 'media', 'the media folder');
    await desk.click('shed-file-tree .row-btn', 'intro.mp4', 'intro.mp4');
    await desk.waitFor(`document.querySelector('shed-file-view .unshown')`, 'the file that cannot be shown');
    await desk.click('shed-file-view .unshown button', 'Download', 'Download');
    await desk.waitFor(`document.querySelector('shed-file-view .progress')`, 'its progress');
    await sleep(400);
    await desk.screenshot(`${OUT}/download.png`);
  }
} finally {
  await done(desk);
}

const phone = ONLY && !['phone-ai', 'phone-markdown'].includes(ONLY) ? null : await signedIn('phone', { width: 390, height: 844, scale: 1.5, mobile: true });
if (phone)
try {
  await phone.click('*', 'claude', 'the AI tab');
  await phone.waitFor(`document.querySelector('shed-ai-tab')`, 'the AI tab');
  await sleep(4000);
  await phone.screenshot(`${OUT}/phone-ai.png`);
  // A README in its View: the project tab ("shed"), README.md.
  const tabs = await phone.eval(`[...document.querySelectorAll('a[href*="/t/"]')].map((a) => [a.getAttribute('href'), a.innerText.split(String.fromCharCode(10))[0]])`);
  const project = tabs.find(([, name]) => name === 'shed');
  if (project) {
    await phone.goto(`${APP}${project[0]}`);
    await phone.click('shed-file-tree *', 'README.md', 'README.md in the tree');
    await phone.waitFor(`document.querySelector('shed-md-view figure.drawn img')`, 'the README with its diagram');
    await sleep(1500);
    await phone.eval(`document.querySelector('shed-file-view .body').scrollTop = 160`);
    await sleep(500);
    await phone.screenshot(`${OUT}/phone-markdown.png`);
  }
} finally {
  await done(phone);
}
console.log(`screenshots in ${OUT}`);
