// node rendre-ecrans.mjs [écran…] : écrit ../ecrans/<n>-<écran>-<clair|sombre>.png (804×1748, soit 402×874 pt à @2x).
// Entrées : ecrans.html, le sprite d'icônes du site (../../../static/icons.svg), Inter (substitut de SF Pro, capture seulement).
import { createRequire } from 'node:module'; import { fileURLToPath } from 'node:url'; import path from 'node:path'; import fs from 'node:fs'; import os from 'node:os';
const { chromium } = createRequire(process.env.PW || '/srv/atelier/cache/pw/node_modules/')('playwright-core');
const dir = path.dirname(fileURLToPath(import.meta.url)), out = path.join(dir, '../ecrans/');
const inter = fs.readFileSync(process.env.INTER || '/srv/atelier/cache/paul-maquette-ios/src/inter.b64', 'utf8').trim();
const sprite = fs.readFileSync(path.join(dir, '../../../static/icons.svg'), 'utf8').replace(/^<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '');
const html = fs.readFileSync(path.join(dir, 'ecrans.html'), 'utf8')
  .replace('/*FONT*/', `@font-face{font-family:"SFproxy";src:url(data:font/woff2;base64,${inter}) format("woff2");font-weight:400 800;size-adjust:97%}`)
  .replace('<!--SPRITE-->', sprite);
const tmp = fs.mkdtempSync(path.join(process.env.TMPDIR || os.tmpdir(), 'ecr-')) + '/e.html'; fs.writeFileSync(tmp, html);
const ALL = ['connexion', 'accueil', 'taches', 'agenda', 'note', 'espaces'], want = process.argv.slice(2).length ? process.argv.slice(2) : ALL;
const b = await chromium.launch({ executablePath: '/usr/bin/chromium-headless-shell', args: ['--no-sandbox', '--disable-dev-shm-usage'] });
for (const t of ['light', 'dark']) {
  const ctx = await b.newContext({ viewport: { width: 402, height: 874 }, deviceScaleFactor: 2, colorScheme: t });
  const p = await ctx.newPage(); p.on('pageerror', e => console.log('ERR', e.message));
  for (const s of want) {
    await p.goto(`file://${tmp}?s=${s}&t=${t}`); await p.waitForFunction(() => document.title === 'ok'); await p.evaluate(() => document.fonts.ready); await p.waitForTimeout(150);
    await p.screenshot({ path: `${out}${ALL.indexOf(s) + 1}-${s}-${t === 'light' ? 'clair' : 'sombre'}.png` });
  }
  await ctx.close();
}
await b.close();
