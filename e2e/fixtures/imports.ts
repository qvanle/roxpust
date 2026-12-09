import { PNG } from './api';

// The AC import fixtures (AC-2 "Import files"), built in memory so the repository keeps readable sources:
// outline-export.zip has 3 folders, 12 docs, 4 images, links between files and one broken link; bad-guard.zip has one
// doc the guard refuses; plain.zip holds two plain free docs (AC-2.9.4).

export const OUTLINE_EXPORT: Record<string, string | Buffer> = {
  'Ops.md': '# Ops\n\nEverything we run.\n',
  'Ops/runbook-a.md': '---\ntitle: Runbook A\ntype: free\n---\nRestart steps.\n',
  'Ops/Disks.md': '# Disks\n\nSee [the style guide](../Guides/Style.md).\n\n![disk](images/disk.png)\n\n![rack](images/rack%20one.png)\n',
  'Ops/On-call.md': 'Who is on call this week.\n',
  'Ops/images/disk.png': PNG,
  'Ops/images/rack one.png': PNG,
  'Guides/Setup.md': 'Read [Disks](../Ops/Disks.md) first, then [the missing page](../Missing.md).\n\n![setup](img/setup.png)\n',
  'Guides/Style.md': 'Write short sentences.\n',
  'Guides/img/setup.png': PNG,
  'Guides/Deep.md': 'Deeper guides.\n',
  'Guides/Deep/Tips.md': '![tip](tip.png)\n\nTips for night shifts.\n',
  'Guides/Deep/tip.png': PNG,
  'Welcome.md': 'Start with [Setup](Guides/Setup.md).\n',
  'FAQ.md': 'Questions and answers.\n',
  'Changelog.md': 'What changed.\n',
};

export const BAD_GUARD: Record<string, string | Buffer> = {
  'Good.md': 'This one is fine.\n',
  'Bad.md': '---\ntype: pillar\n---\nA pillar cannot sit in the free area.\n',
};

export const PLAIN: Record<string, string | Buffer> = {
  'One.md': 'First plain doc.\n',
  'Two.md': 'Second plain doc.\n',
};

const CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(b: Buffer) {
  let c = 0xffffffff;
  for (const x of b) c = CRC[(c ^ x) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** A stored (uncompressed) .zip with UTF-8 names. */
export function zip(files: Record<string, string | Buffer>): Buffer {
  const locals: Buffer[] = [];
  const central: Buffer[] = [];
  let offset = 0;
  for (const [name, content] of Object.entries(files)) {
    const data = Buffer.isBuffer(content) ? content : Buffer.from(content, 'utf8');
    const fname = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4); local.writeUInt16LE(0x0800, 6); local.writeUInt16LE(0, 8);
    local.writeUInt32LE(0, 10); local.writeUInt32LE(crc, 14); local.writeUInt32LE(data.length, 18); local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(fname.length, 26); local.writeUInt16LE(0, 28);
    locals.push(local, fname, data);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0); cd.writeUInt16LE(20, 4); cd.writeUInt16LE(20, 6); cd.writeUInt16LE(0x0800, 8); cd.writeUInt16LE(0, 10);
    cd.writeUInt32LE(0, 12); cd.writeUInt32LE(crc, 16); cd.writeUInt32LE(data.length, 20); cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(fname.length, 28); cd.writeUInt32LE(offset, 42);
    central.push(cd, fname);
    offset += 30 + fname.length + data.length;
  }
  const cdBuf = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(Object.keys(files).length, 8); end.writeUInt16LE(Object.keys(files).length, 10);
  end.writeUInt32LE(cdBuf.length, 12); end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cdBuf, end]);
}
