// The helper's plan with one change, to give a reference for text with emoji: its merge works on whole
// characters instead of UTF-16 units. Written to target/ref/; roxpro itself is not touched.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
const helper = resolve('../../example/roxpro/helper/src');
let src = readFileSync(`${helper}/plan.ts`, 'utf8');
const fixed = src.includes('for (const c of op.insert)');   // roxpro already merges by whole character
const swap = (from, to) => {
  if (fixed) return;
  if (!src.includes(from)) throw new Error(`plan.ts changed: ${from}`);
  src = src.replace(from, to);
};
swap('for (let k = 0; k < op.insert.length; k++) out.push({ key: op.insert[k], insert: op.insert[k], marks });', 'for (const c of op.insert) out.push({ key: c, insert: c, marks });');
swap('  // where each base character is now', "  const offset = [0];\n  for (const it of cur) offset.push(offset.at(-1)! + (typeof it.insert === 'string' ? it.insert.length : 1));\n  // where each base character is now");
swap('return map[i] + 1;', 'return offset[map[i] + 1];');
swap('return map[i];\n    return cur.length;', 'return offset[map[i]];\n    return offset[cur.length];');
swap('changes.push({ at: map[i], del: 1 });', 'changes.push({ at: offset[map[i]], del: offset[map[i] + 1] - offset[map[i]] });');
swap('changes.push({ at: map[i], fmt: { len: 1, attrs } });', 'changes.push({ at: offset[map[i]], fmt: { len: offset[map[i] + 1] - offset[map[i]], attrs } });');
src = src.replace(/from 'yjs'/, `from '${resolve(helper, '../../node_modules/yjs/dist/yjs.mjs')}'`).replace(/from '\.\//g, `from '${helper}/`);
mkdirSync('target/ref', { recursive: true });
writeFileSync('target/ref/plan.ts', src);
