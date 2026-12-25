const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { spawn, spawnSync } = require('node:child_process');

const base = __dirname;
const project = path.join(base, 'target', 'versoes-run', 'projeto-versoes');
if (!path.resolve(project).startsWith(path.resolve(base, 'target') + path.sep)) throw new Error('unsafe fixture path');
fs.rmSync(project, { recursive: true, force: true });
fs.cpSync(path.join(base, 'projeto-versoes'), project, { recursive: true, filter: p => !p.split(path.sep).includes('target') });
const java = 'C:/Program Files/Java/jdk-21.0.10/bin/java.exe';
const maven = 'C:/Program Files/apache-maven-3.9.16';
const args = [`-Dclassworlds.conf=${maven}/bin/m2.conf`, `-Dmaven.home=${maven}`, `-Dmaven.multiModuleProjectDirectory=${project}`, '-cp', `${maven}/boot/plexus-classworlds-2.11.0.jar`, 'org.codehaus.plexus.classworlds.launcher.Launcher', '-o', '-B', 'package'];
const snapA = path.join(base, 'target', 'versoes-run', 'snapshot-A');
const snapB = path.join(base, 'target', 'versoes-run', 'snapshot-B');
function build() {
  const r = spawnSync(java, args, { cwd: project, encoding: 'utf8', timeout: 60000 });
  if (r.status !== 0) throw new Error(`build failed ${r.status}: ${r.stdout} ${r.stderr}`);
  return { exit: r.status, recompiling: r.stdout.includes('Recompiling the module') };
}
function copySnapshot(dest) { fs.cpSync(path.join(project, 'target/classes'), dest, { recursive: true }); }
function hash(p) { return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex'); }
function start(name, snapshot) {
  const startedAt = new Date().toISOString();
  const child = spawn(java, ['-cp', snapshot, 'local.blackhole.Versoes'], { stdio: ['pipe', 'pipe', 'pipe'] });
  const obj = { name, snapshot, startedAt, pid: child.pid, stdout: '', stderr: '', exit: null };
  child.stdout.on('data', b => obj.stdout += b.toString());
  child.stderr.on('data', b => obj.stderr += b.toString());
  child.on('exit', (code, signal) => { obj.exit = { code, signal }; });
  return { child, obj };
}
async function until(check, ms = 10000) {
  const start = Date.now();
  while (!check()) { if (Date.now() - start > ms) throw new Error('timeout'); await new Promise(r => setTimeout(r, 50)); }
}
async function main() {
  const b1 = build(); copySnapshot(snapA);
  const a = start('A', snapA); await until(() => a.obj.stdout.includes('PRONTA'));
  const target = path.join(project, 'src/main/java/local/blackhole/Alvo.java');
  fs.writeFileSync(target, fs.readFileSync(target, 'utf8').replace('"A"', '"B"'));
  const b2 = build(); copySnapshot(snapB);
  const b = start('B', snapB); await until(() => b.obj.stdout.includes('PRONTA'));
  b.child.stdin.write('somente B\n');
  await until(() => b.obj.stdout.includes('VERSAO=B'));
  a.child.stdin.write('somente A\n');
  await until(() => a.obj.stdout.includes('VERSAO=A'));
  a.child.kill(); await until(() => a.obj.exit !== null);
  const bAliveAfterAStop = b.obj.exit === null;
  b.child.stdin.write('fim B\n');
  await until(() => b.obj.exit !== null);
  console.log(JSON.stringify({ buildA: b1, buildB: b2, classA: hash(path.join(snapA, 'local/blackhole/Alvo.class')), classB: hash(path.join(snapB, 'local/blackhole/Alvo.class')), a: a.obj, b: b.obj, bAliveAfterAStop }, null, 2));
}
main().catch(e => { console.error(e); process.exitCode = 1; });
