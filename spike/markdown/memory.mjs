// Peak resident memory and time: the helper on Node against the Rust binary, same requests, same I/O.
import { execFileSync, spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
const ROXPRO = '../../example/roxpro';
if (process.argv[2] === 'run') {
  const { handle } = await import(`${ROXPRO}/helper/src/server.ts`);
  console.log(JSON.stringify(JSON.parse(readFileSync(0, 'utf8')).map(handle)));
} else {
  const { handle } = await import(`${ROXPRO}/helper/src/server.ts`);
  const doc = Array.from({ length: 1000 }, (_, i) => `## Mục ${i}\n\nĐội **vận hành** kiểm tra _đường truyền_ và [hồ sơ](https://x.test/${i}) 😀.\n\n- [ ] việc ${i}`).join('\n\n');
  const blocks = handle({ op: 'parse', markdown: doc }).blocks.map((b) => ({ type: b.type, attrs: b.attrs, state: b.state }));
  const all = JSON.parse(readFileSync('target/requests.json', 'utf8')).filter((r) => r.op !== 'plan');
  const loads = {
    'one small request': [{ op: 'init', markdown: 'hello' }],
    '3000-block doc: parse, render': [{ op: 'parse', markdown: doc }, { op: 'render', blocks }],
    [`${all.length} requests in a row`]: all,
  };
  console.log('load'.padEnd(34), 'Node helper'.padEnd(18), 'Rust');
  for (const [name, requests] of Object.entries(loads)) {
    const input = JSON.stringify(requests);
    const measure = (cmd) => {
      const r = spawnSync('/usr/bin/time', ['-l', ...cmd], { input, maxBuffer: 1 << 30 });
      if (r.status) throw new Error(r.stderr.toString());
      const err = r.stderr.toString();
      return `${(Number(/(\d+)\s+maximum resident set size/.exec(err)[1]) / 2 ** 20).toFixed(0)} MiB ${/([\d.]+) real/.exec(err)[1]} s`;
    };
    console.log(name.padEnd(34), measure([process.execPath, 'memory.mjs', 'run']).padEnd(18), measure(['./target/release/markdown-spike']));
  }
}
