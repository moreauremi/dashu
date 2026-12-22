// node rendre-icones.mjs : écrit les 3 icônes 1024 px dans ../icone/ (Chromium sans tête, playwright-core).
import { createRequire } from 'node:module'; import { fileURLToPath } from 'node:url'; import path from 'node:path';
const req = createRequire(process.env.PW || '/srv/atelier/cache/pw/node_modules/');
const { chromium } = req('playwright-core');
const dir = path.dirname(fileURLToPath(import.meta.url)), out = path.join(dir, '../icone/');
const b = await chromium.launch({ executablePath: '/usr/bin/chromium-headless-shell', args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const p = await b.newPage({ viewport: { width: 1024, height: 1024 }, deviceScaleFactor: 1 });
for (const [v, f, omit] of [['clair','icone-1024-clair.png',false],['sombre','icone-1024-sombre.png',true],['teinte','icone-1024-teinte.png',false]]) {
  await p.goto('file://' + dir + '/icone.html?v=' + v); await p.waitForFunction(() => document.title === 'ok');
  await p.locator('#i').screenshot({ path: out + f, omitBackground: omit });
}
await b.close();
