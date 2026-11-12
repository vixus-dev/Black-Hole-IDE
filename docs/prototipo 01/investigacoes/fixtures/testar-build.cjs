const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { spawnSync } = require('node:child_process');

const base = __dirname;
const original = path.join(base, 'projeto-eco');
const project = path.join(base, 'target', 'build-run', 'projeto-eco');
if (!path.resolve(project).startsWith(path.resolve(base, 'target') + path.sep)) throw new Error('unsafe fixture path');
fs.rmSync(project, { recursive: true, force: true });
fs.cpSync(original, project, { recursive: true, filter: p => !p.split(path.sep).includes('target') });
const java = 'C:/Program Files/Java/jdk-21.0.10/bin/java.exe';
const maven = 'C:/Program Files/apache-maven-3.9.16';
const mavenArgs = [`-Dclassworlds.conf=${maven}/bin/m2.conf`, `-Dmaven.home=${maven}`, `-Dmaven.multiModuleProjectDirectory=${project}`, '-cp', `${maven}/boot/plexus-classworlds-2.11.0.jar`, 'org.codehaus.plexus.classworlds.launcher.Launcher', '-o', '-B', 'package'];
const source = path.join(project, 'src/main/java/local/blackhole/Eco.java');
const compiled = path.join(project, 'target/classes/local/blackhole/Eco.class');
const dep = 'C:/Users/vixus/.m2/repository/org/apache/commons/commons-lang3/3.18.0/commons-lang3-3.18.0.jar';
function hash(p) { return fs.existsSync(p) ? crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex') : null; }
function build(label) {
  const before = Date.now();
  const r = spawnSync(java, mavenArgs, { cwd: project, encoding: 'utf8', timeout: 60000 });
  return { label, ms: Date.now() - before, exit: r.status, hash: hash(compiled), mtime: fs.existsSync(compiled) ? fs.statSync(compiled).mtime.toISOString() : null, lines: (r.stdout + r.stderr).split(/\r?\n/).filter(x => /Recompiling|Nothing to compile|BUILD SUCCESS|BUILD FAILURE|COMPILATION ERROR|cannot find symbol|Total time/.test(x)) };
}
function run(label) {
  const r = spawnSync(java, ['-cp', `${path.join(project, 'target/classes')};${dep}`, 'local.blackhole.Eco'], { cwd: project, encoding: 'utf8', timeout: 10000 });
  return { label, exit: r.status, stdout: r.stdout.trim(), stderr: r.stderr.trim() };
}
const results = [];
results.push(build('primeira preparacao com cache Maven existente'));
results.push(run('primeira execucao'));
results.push(build('novo Run sem edicao'));
const first = fs.readFileSync(source, 'utf8');
fs.writeFileSync(source, first.replace('"café"', '"edição"'));
results.push(build('edicao pequena salva'));
results.push(run('execucao da edicao salva'));
fs.writeFileSync(source, fs.readFileSync(source, 'utf8').replace('StringUtils.upperCase', 'StringUtils.metodoInexistente'));
results.push(build('erro de compilacao'));
results.push({ label: 'classe anterior apos falha', hash: hash(compiled) });
console.log(JSON.stringify({ project, java, maven, dependency: dep, results }, null, 2));
