const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(__dirname, '..', '..');
const files = [];
function visit(dir) {
  for (const item of fs.readdirSync(dir, { withFileTypes: true })) {
    if (item.name === 'target') continue;
    const p = path.join(dir, item.name);
    if (item.isDirectory()) visit(p);
    else if (p.endsWith('.md')) files.push(p);
  }
}
visit(root);
files.push(path.resolve(root, '..', 'ai', 'knowledge', 'index.md'));
const missing = [];
for (const file of files) {
  const text = fs.readFileSync(file, 'utf8');
  for (const match of text.matchAll(/\]\(([^)]+)\)/g)) {
    const raw = match[1].split('#')[0];
    if (!raw || /^[a-z]+:/i.test(raw)) continue;
    const target = path.resolve(path.dirname(file), decodeURIComponent(raw));
    if (!fs.existsSync(target)) missing.push({ file: path.relative(root, file), target: raw });
  }
}
console.log(JSON.stringify({ checkedMarkdownFiles: files.length, missing }, null, 2));
if (missing.length) process.exitCode = 1;
