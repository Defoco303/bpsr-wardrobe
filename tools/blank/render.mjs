// 使い方: node tools/blank/render.mjs [出力先] ["n=60&spp=160"]
import http from 'node:http'; import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import { spawn } from 'node:child_process'; import { fileURLToPath } from 'node:url';
const here = path.dirname(fileURLToPath(import.meta.url)), out = process.argv[2] ?? path.join(here, '../../ui/blank'), q = process.argv[3] ?? '';
const BG = JSON.parse(fs.readFileSync(path.join(here, 'bg.json'))); fs.mkdirSync(out, { recursive: true });
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'blank-')); let edge;
const end = () => { edge.once('exit', () => { try { fs.rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }) } catch {} process.exit() }); edge.kill(); setTimeout(() => process.exit(), 3000) };
const sv = http.createServer((r, s) => { if (r.method === 'GET') { if (r.url === '/bg') return s.end(JSON.stringify(BG)); s.setHeader('content-type', 'text/html'); return s.end(fs.readFileSync(path.join(here, 'render.html'))) }
  const b = []; r.on('data', d => b.push(d)); r.on('end', () => { s.end(); const d = Buffer.concat(b); if (r.url === '/log') console.log(String(d)); else if (r.url === '/end') end(); else if (/^\/\d\d$/.test(r.url)) fs.writeFileSync(path.join(out, r.url.slice(1) + '.webp'), d) }) });
sv.listen(0, '127.0.0.1', () => { edge = spawn('C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', ['--headless=new', '--no-first-run', `--user-data-dir=${tmp}`, `http://127.0.0.1:${sv.address().port}/?${q}`], { stdio: 'ignore' }) });
