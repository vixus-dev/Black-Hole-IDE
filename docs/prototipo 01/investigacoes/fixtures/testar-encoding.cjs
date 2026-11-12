const path = require('node:path');
const { spawnSync } = require('node:child_process');
const java = 'C:/Program Files/Java/jdk-21.0.10/bin/java.exe';
const classes = path.join(__dirname, 'projeto-eco', 'target', 'classes');
const dependency = 'C:/Users/vixus/.m2/repository/org/apache/commons/commons-lang3/3.18.0/commons-lang3-3.18.0.jar';
for (const option of [[], ['-Dstdout.encoding=UTF-8']]) {
  const r = spawnSync(java, [...option, '-cp', `${classes};${dependency}`, 'local.blackhole.Eco']);
  console.log(JSON.stringify({ option, exit: r.status, hex: r.stdout.toString('hex'), utf8: r.stdout.toString('utf8'), windows1252: new TextDecoder('windows-1252').decode(r.stdout) }));
}
