const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { spawn } = require('node:child_process');
const { pathToFileURL } = require('node:url');

const base = __dirname;
const server = 'C:/Users/vixus/.vscode/extensions/redhat.java-1.58.0-win32-x64/server';
const java = 'C:/Users/vixus/.vscode/extensions/redhat.java-1.58.0-win32-x64/jre/25.0.4.1-win32-x86_64/bin/java.exe';
const jdk21 = 'C:/Program Files/Java/jdk-21.0.10';
const debugBundle = 'C:/Users/vixus/.vscode/extensions/vscjava.vscode-java-debug-0.60.0/server/com.microsoft.java.debug.plugin-0.53.2.jar';
const launcher = fs.readdirSync(path.join(server, 'plugins')).find(x => x.startsWith('org.eclipse.equinox.launcher_') && x.endsWith('.jar'));
const data = path.join(base, 'target', 'jdtls-workspace-build');
fs.mkdirSync(data, { recursive: true });
const config = path.join(base, 'target', 'jdtls-config');
fs.mkdirSync(config, { recursive: true });
fs.copyFileSync(path.join(server, 'config_win', 'config.ini'), path.join(config, 'config.ini'));
const project = path.join(base, 'target', 'jdtls-run', 'projeto-eco');
if (!path.resolve(project).startsWith(path.resolve(base, 'target') + path.sep)) throw new Error('unsafe fixture path');
fs.rmSync(project, { recursive: true, force: true });
fs.cpSync(path.join(base, 'projeto-eco'), project, { recursive: true, filter: p => !p.split(path.sep).includes('target') });
const file = path.join(project, 'src/main/java/local/blackhole/Eco.java');
const compiled = path.join(project, 'target/classes/local/blackhole/Eco.class');
const classHash = () => fs.existsSync(compiled) ? crypto.createHash('sha256').update(fs.readFileSync(compiled)).digest('hex') : null;
const classMtime = () => fs.existsSync(compiled) ? fs.statSync(compiled).mtime.toISOString() : null;
const uri = pathToFileURL(file).href;
const projectUri = pathToFileURL(project).href;
const args = ['-Xms256m', '-Xmx1g', '-jar', path.join(server, 'plugins', launcher), '-configuration', config, '-data', data];
const child = spawn(java, args, { stdio: ['pipe', 'pipe', 'pipe'] });
let buffer = Buffer.alloc(0), nextId = 1;
const pending = new Map(), diagnostics = [], errors = [];
child.stderr.on('data', b => { const s = b.toString(); if (errors.join('').length < 10000) errors.push(s); });
function send(message) {
  const payload = Buffer.from(JSON.stringify(message), 'utf8');
  child.stdin.write(`Content-Length: ${payload.length}\r\n\r\n`);
  child.stdin.write(payload);
}
function request(method, params) {
  const id = nextId++;
  send({ jsonrpc: '2.0', id, method, params });
  return new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
}
child.stdout.on('data', b => {
  buffer = Buffer.concat([buffer, b]);
  while (true) {
    const end = buffer.indexOf('\r\n\r\n');
    if (end < 0) break;
    const match = buffer.subarray(0, end).toString().match(/Content-Length:\s*(\d+)/i);
    if (!match) { buffer = buffer.subarray(end + 4); continue; }
    const length = Number(match[1]);
    if (buffer.length < end + 4 + length) break;
    const body = buffer.subarray(end + 4, end + 4 + length).toString('utf8');
    buffer = buffer.subarray(end + 4 + length);
    let msg; try { msg = JSON.parse(body); } catch { continue; }
    if (msg.id !== undefined && pending.has(msg.id)) {
      const p = pending.get(msg.id); pending.delete(msg.id);
      msg.error ? p.reject(msg.error) : p.resolve(msg.result);
    } else if (msg.method === 'textDocument/publishDiagnostics' && msg.params?.uri === uri) {
      diagnostics.push({ at: new Date().toISOString(), items: msg.params.diagnostics.map(d => ({ message: d.message, range: d.range, severity: d.severity })) });
    } else if (msg.id !== undefined && msg.method) {
      send({ jsonrpc: '2.0', id: msg.id, result: null });
    }
  }
});
const delay = ms => new Promise(r => setTimeout(r, ms));
const source = fs.readFileSync(file, 'utf8');
const changed = source.replace('System.out.println("ECO="', 'System.out.println("á😀" + NAO_EXISTE + "ECO="');
async function main() {
  const initialized = await request('initialize', {
    processId: process.pid, rootUri: projectUri,
    workspaceFolders: [{ uri: projectUri, name: 'projeto-eco' }],
    capabilities: { textDocument: { publishDiagnostics: { relatedInformation: true }, synchronization: { didSave: true } }, workspace: { workspaceFolders: true, configuration: true } },
    initializationOptions: { bundles: [debugBundle], settings: { java: { configuration: { runtimes: [{ name: 'JavaSE-21', path: jdk21, default: true }] }, import: { maven: { enabled: true } } } } }
  });
  send({ jsonrpc: '2.0', method: 'initialized', params: {} });
  send({ jsonrpc: '2.0', method: 'textDocument/didOpen', params: { textDocument: { uri, languageId: 'java', version: 1, text: source } } });
  await delay(12000);
  const commandResults = {};
  for (const [name, command, commandArgs] of [
    ['mainClasses', 'vscode.java.resolveMainClass', [projectUri]],
    ['classpaths', 'java.project.getClasspaths', [uri, { scope: 'runtime' }]],
    ['buildWorkspace', 'vscode.java.buildWorkspace', [JSON.stringify({ projectName: 'projeto-eco', mainClass: 'local.blackhole.Eco', isFullBuild: false })]]
  ]) {
    try { commandResults[name] = await Promise.race([request('workspace/executeCommand', { command, arguments: commandArgs }), delay(15000).then(() => { throw new Error('timeout'); })]); }
    catch (e) { commandResults[name] = { error: e.message || e }; }
  }
  const firstBuild = { hash: classHash(), mtime: classMtime() };
  commandResults.repeatBuild = await request('workspace/executeCommand', { command: 'vscode.java.buildWorkspace', arguments: [JSON.stringify({ projectName: 'projeto-eco', mainClass: 'local.blackhole.Eco', isFullBuild: false })] });
  const repeatBuild = { hash: classHash(), mtime: classMtime() };
  send({ jsonrpc: '2.0', method: 'textDocument/didChange', params: { textDocument: { uri, version: 2 }, contentChanges: [{ text: changed }] } });
  await delay(16000);
  const saved = source.replace('"café"', '"novo"');
  fs.writeFileSync(file, saved, 'utf8');
  send({ jsonrpc: '2.0', method: 'textDocument/didChange', params: { textDocument: { uri, version: 3 }, contentChanges: [{ text: saved }] } });
  send({ jsonrpc: '2.0', method: 'textDocument/didSave', params: { textDocument: { uri }, text: saved } });
  await delay(8000);
  commandResults.savedEditBuild = await request('workspace/executeCommand', { command: 'vscode.java.buildWorkspace', arguments: [JSON.stringify({ projectName: 'projeto-eco', mainClass: 'local.blackhole.Eco', isFullBuild: false })] });
  const savedBuild = { hash: classHash(), mtime: classMtime() };
  const cp = commandResults.classpaths?.classpaths || [];
  const launch = spawn(java, ['-cp', cp.join(';'), 'local.blackhole.Eco'], { stdio: ['ignore', 'pipe', 'pipe'] });
  let launchOut = '', launchErr = '';
  launch.stdout.on('data', b => launchOut += b.toString());
  launch.stderr.on('data', b => launchErr += b.toString());
  const launchExit = await new Promise(resolve => launch.on('exit', resolve));
  const broken = saved.replace('StringUtils.upperCase', 'StringUtils.metodoInexistente');
  fs.writeFileSync(file, broken, 'utf8');
  send({ jsonrpc: '2.0', method: 'textDocument/didChange', params: { textDocument: { uri, version: 4 }, contentChanges: [{ text: broken }] } });
  send({ jsonrpc: '2.0', method: 'textDocument/didSave', params: { textDocument: { uri }, text: broken } });
  await delay(8000);
  commandResults.brokenBuild = await request('workspace/executeCommand', { command: 'vscode.java.buildWorkspace', arguments: [JSON.stringify({ projectName: 'projeto-eco', mainClass: 'local.blackhole.Eco', isFullBuild: false })] });
  const brokenBuild = { hash: classHash(), mtime: classMtime() };
  const commands = initialized.capabilities?.executeCommandProvider?.commands || [];
  const errorLine = changed.split(/\r?\n/).find(x => x.includes('NAO_EXISTE'));
  const utf16Start = errorLine.indexOf('NAO_EXISTE');
  const result = { serverVersion: '1.63.0.202610161533', debugBundle, initialize: { capabilities: Object.keys(initialized.capabilities || {}), relevantCommands: commands.filter(x => /classpath|launch|debug|build|mainclass|mainClass/i.test(x)) }, commandResults, firstBuild, repeatBuild, savedBuild, brokenBuild, launch: { exit: launchExit, stdout: launchOut.trim(), stderr: launchErr.trim() }, diagnostics, expectedError: 'NAO_EXISTE', expectedUtf16Range: [utf16Start, utf16Start + 10], unsavedErrorWasSaved: false, stderrTail: errors.join('').slice(-3000) };
  console.log(JSON.stringify(result, null, 2));
  await request('shutdown', null); send({ jsonrpc: '2.0', method: 'exit', params: null });
}
const timeout = setTimeout(() => { console.error('TIMEOUT', errors.join('').slice(-2000)); child.kill(); process.exitCode = 2; }, 120000);
main().catch(e => { console.error('ERROR', e, errors.join('').slice(-2000)); child.kill(); process.exitCode = 1; }).finally(() => clearTimeout(timeout));
