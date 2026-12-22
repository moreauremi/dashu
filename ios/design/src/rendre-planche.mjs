import { createRequire } from 'node:module'; import { fileURLToPath } from 'node:url'; import path from 'node:path';
const { chromium } = createRequire(process.env.PW || '/srv/atelier/cache/pw/node_modules/')('playwright-core');
const dir = path.dirname(fileURLToPath(import.meta.url));
const b = await chromium.launch({ executablePath: '/usr/bin/chromium-headless-shell', args: ['--no-sandbox', '--disable-dev-shm-usage'] });
const p = await b.newPage({ viewport: { width: 1500, height: 880 } });
await p.goto('file://' + dir + '/planche-icone.html'); await p.waitForTimeout(300);
await p.screenshot({ path: path.join(dir, '../icone/planche-icone.png') }); await b.close();
