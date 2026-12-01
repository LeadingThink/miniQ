import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { checkPeRuntime, parsePeImports } from './check-pe-runtime.mjs';

const CLI = fileURLToPath(new URL('./check-pe-runtime.mjs', import.meta.url));
const OPTIONAL = 0x98;
const SECTION = OPTIONAL + 240;
const RAW = 0x400;
const RVA = 0x2000;
const NORMAL = 0x20;
const DELAY = 0x120;
const NAMES = 0x300;

function directory(buffer, index, offset, size) {
  buffer.writeUInt32LE(RVA + offset, OPTIONAL + 112 + index * 8);
  buffer.writeUInt32LE(size, OPTIONAL + 116 + index * 8);
}

/** @param {{ normal?: string[], delay?: string[], legacyDelay?: boolean, rawSize?: number }} [options] */
function fixture({ normal = [], delay = [], legacyDelay = false, rawSize = 0x1000 } = {}) {
  const buffer = Buffer.alloc(RAW + rawSize);
  buffer.write('MZ');
  buffer.writeUInt32LE(0x80, 0x3c);
  buffer.write('PE\0\0', 0x80);
  buffer.writeUInt16LE(0x8664, 0x84);
  buffer.writeUInt16LE(1, 0x86);
  buffer.writeUInt16LE(240, 0x94);
  buffer.writeUInt16LE(0x22, 0x96);
  buffer.writeUInt16LE(0x20b, OPTIONAL);
  const imageBase = legacyDelay ? 0x10000000n : 0x140000000n;
  buffer.writeBigUInt64LE(imageBase, OPTIONAL + 24);
  buffer.writeUInt32LE(0x1000, OPTIONAL + 32);
  buffer.writeUInt32LE(0x200, OPTIONAL + 36);
  buffer.writeUInt32LE(0x2000 + Math.ceil(rawSize / 0x1000) * 0x1000, OPTIONAL + 56);
  buffer.writeUInt32LE(RAW, OPTIONAL + 60);
  buffer.writeUInt32LE(16, OPTIONAL + 108);
  buffer.write('.rdata', SECTION);
  buffer.writeUInt32LE(rawSize, SECTION + 8);
  buffer.writeUInt32LE(RVA, SECTION + 12);
  buffer.writeUInt32LE(rawSize, SECTION + 16);
  buffer.writeUInt32LE(RAW, SECTION + 20);
  buffer.writeUInt32LE(0x40000040, SECTION + 36);
  let nameOffset = NAMES;
  /** @type {[string[], number, number, number][]} */
  const directories = [
    [normal, NORMAL, 20, 1], [delay, DELAY, 32, 13],
  ];
  for (const [names, offset, stride, index] of directories) {
    if (!names.length) continue;
    directory(buffer, index, offset, (names.length + 1) * stride);
    for (const [i, name] of names.entries()) {
      const descriptor = RAW + offset + i * stride;
      const nameRva = RVA + nameOffset;
      buffer.writeUInt32LE(names === delay && legacyDelay
        ? Number(imageBase) + nameRva : nameRva, descriptor + (index === 13 ? 4 : 12));
      if (index === 13) buffer.writeUInt32LE(legacyDelay ? 0 : 1, descriptor);
      // Real file-backed IAT/INT RVAs, terminated by zero thunk entries.
      buffer.writeUInt32LE(RVA + 0x280, descriptor + (index === 13 ? 12 : 16));
      buffer.writeUInt32LE(RVA + 0x290, descriptor + (index === 13 ? 16 : 0));
      buffer.write(`${name}\0`, RAW + nameOffset, 'ascii');
      nameOffset += Buffer.byteLength(name, 'ascii') + 1;
    }
  }
  return buffer;
}

test('parses real section RVAs for normal and delay imports, preserving order and duplicates', () => {
  assert.deepEqual(checkPeRuntime(fixture({
    normal: ['KERNEL32.dll', 'USER32.dll'], delay: ['SHELL32.dll', 'KERNEL32.dll'],
  })), [
    { kind: 'normal', dll: 'KERNEL32.dll' }, { kind: 'normal', dll: 'USER32.dll' },
    { kind: 'delay', dll: 'SHELL32.dll' }, { kind: 'delay', dll: 'KERNEL32.dll' },
  ]);
});

test('supports legacy VA-based delay descriptors using ImageBase', () => {
  assert.deepEqual(checkPeRuntime(fixture({ delay: ['ADVAPI32.dll'], legacyDelay: true })),
    [{ kind: 'delay', dll: 'ADVAPI32.dll' }]);
});

for (const dll of [
  'VCRUNTIME140.dll', 'vCrUnTiMe140_1.DlL', 'MSVCP140.dll', 'msvcp_win.dll',
  'MSVCR120.dll', 'msvcrt.dll', 'UcRtBaSe.DLL', 'API-MS-WIN-CRT-stdio-l1-1-0.dll',
]) {
  for (const kind of ['normal', 'delay']) {
    test(`rejects ${kind} runtime ${dll}`, () => {
      assert.throws(() => checkPeRuntime(fixture({ [kind]: [dll] })), /Forbidden dynamic runtime/);
    });
  }
}

test('allows system DLLs, empty imports, and unrelated api sets', () => {
  assert.deepEqual(checkPeRuntime(fixture()), []);
  assert.equal(checkPeRuntime(fixture({ normal: [
    'ntdll.dll', 'WS2_32.dll', 'api-ms-win-core-synch-l1-2-0.dll',
  ] })).length, 3);
});

test('reports every forbidden DLL without truncation', () => {
  assert.throws(() => checkPeRuntime(fixture({
    normal: ['VCRUNTIME140.dll', 'MSVCP140.dll'], delay: ['ucrtbase.dll'],
  })), (error) => error instanceof Error
    && ['VCRUNTIME140.dll (normal)', 'MSVCP140.dll (normal)', 'ucrtbase.dll (delay)']
    .every((name) => error.message.includes(name)));
});

/** @type {[string, (buffer: Buffer) => void, RegExp][]} */
const malformed = [
  ['DOS signature', (b) => b.writeUInt16LE(0, 0), /MZ/],
  ['PE offset', (b) => b.writeUInt32LE(0xfffffff0, 0x3c), /outside/],
  ['PE overlaps DOS', (b) => b.writeUInt32LE(2, 0x3c), /overlaps/],
  ['PE signature', (b) => b.writeUInt32LE(0, 0x80), /signature/],
  ['x86 machine', (b) => b.writeUInt16LE(0x14c, 0x84), /x64/],
  ['PE32 magic', (b) => b.writeUInt16LE(0x10b, OPTIONAL), /PE32\+/],
  ['short optional header', (b) => b.writeUInt16LE(80, 0x94), /too short/],
  ['too many directories', (b) => b.writeUInt32LE(17, OPTIONAL + 108), /directory count/],
  ['no sections', (b) => b.writeUInt16LE(0, 0x86), /no sections/],
  ['truncated section table', (b) => b.writeUInt16LE(65535, 0x86), /section table/],
  ['small headers', (b) => b.writeUInt32LE(100, OPTIONAL + 60), /SizeOfHeaders/],
  ['large headers', (b) => b.writeUInt32LE(b.length + 1, OPTIONAL + 60), /SizeOfHeaders/],
  ['raw section outside file', (b) => b.writeUInt32LE(b.length, SECTION + 20), /raw data/],
  ['raw section overlaps headers', (b) => b.writeUInt32LE(1, SECTION + 20), /overlaps headers/],
  ['section overlaps virtual headers', (b) => b.writeUInt32LE(1, SECTION + 12), /overlaps headers/],
  ['section RVA overflow', (b) => b.writeUInt32LE(0xfffffff0, SECTION + 12), /exceeds image/],
  ['small image', (b) => b.writeUInt32LE(RVA + 1, OPTIONAL + 56), /exceeds image/],
  ['directory zero RVA', (b) => b.writeUInt32LE(0, OPTIONAL + 120), /inconsistent/],
  ['directory zero size', (b) => b.writeUInt32LE(0, OPTIONAL + 124), /inconsistent/],
  ['unmapped directory', (b) => directory(b, 1, 0x1000, 40), /RVA/],
  ['directory exceeds section', (b) => directory(b, 1, 0xff0, 40), /RVA range/],
  ['directory size overflow', (b) => directory(b, 1, NORMAL, 0xffffffff), /RVA range/],
  ['missing null descriptor', (b) => directory(b, 1, NORMAL, 20), /null descriptor/],
  ['partial null descriptor', (b) => directory(b, 1, NORMAL, 39), /null descriptor/],
  ['zero name RVA', (b) => b.writeUInt32LE(0, RAW + NORMAL + 12), /invalid RVA/],
  ['unmapped name', (b) => b.writeUInt32LE(0x1800, RAW + NORMAL + 12), /unmapped RVA/],
  ['empty name', (b) => b.writeUInt8(0, RAW + NAMES), /empty DLL/],
  ['non ASCII name', (b) => b.writeUInt8(0xff, RAW + NAMES), /ASCII basename/],
  ['path instead of DLL basename', (b) => b.writeUInt8(92, RAW + NAMES), /ASCII basename/],
  ['unterminated name', (b) => b.fill(65, RAW + NAMES), /unterminated/],
];
for (const [label, mutate, pattern] of malformed) {
  test(`rejects malformed PE: ${label}`, () => {
    const buffer = fixture({ normal: ['KERNEL32.dll'] });
    mutate(buffer);
    assert.throws(() => parsePeImports(buffer), pattern);
  });
}

test('rejects short files and non-Buffer input with deliberate errors', () => {
  for (const size of [0, 2, 63, 128, OPTIONAL + 239]) {
    assert.throws(() => parsePeImports(fixture().subarray(0, size)), /Invalid PE:/);
  }
  assert.throws(() => parsePeImports(new Uint8Array(64)), /Expected a Buffer/);
});

test('does not interpret absent data directories as present', () => {
  const buffer = fixture({ normal: ['VCRUNTIME140.dll'], delay: ['ucrtbase.dll'] });
  buffer.writeUInt32LE(1, OPTIONAL + 108);
  assert.deepEqual(checkPeRuntime(buffer), []);
});

test('reads an import directory and DLL name from file-backed headers', () => {
  const buffer = fixture({ normal: ['KERNEL32.dll'] });
  buffer.copy(buffer, 0x200, RAW + NORMAL, RAW + NORMAL + 40);
  buffer.writeUInt32LE(0x200, OPTIONAL + 120);
  buffer.writeUInt32LE(0x260, 0x200 + 12);
  buffer.write('USER32.dll\0', 0x260);
  assert.deepEqual(checkPeRuntime(buffer), [{ kind: 'normal', dll: 'USER32.dll' }]);
});

test('rejects zero-filled virtual tails and names terminated only outside their section', () => {
  const buffer = fixture({ normal: ['KERNEL32.dll'] });
  buffer.writeUInt32LE(0x800, SECTION + 16);
  buffer.writeUInt32LE(RVA + 0x900, RAW + NORMAL + 12);
  assert.throws(() => parsePeImports(buffer), /unbacked virtual data/);
  buffer.writeUInt32LE(RVA + 0x700, RAW + NORMAL + 12);
  buffer.fill(65, RAW + 0x700, RAW + 0x800);
  assert.throws(() => parsePeImports(buffer), /unterminated/);
});

test('rejects ambiguous overlapping virtual or raw section mappings', () => {
  for (const virtualOverlap of [true, false]) {
    const buffer = fixture();
    buffer.writeUInt16LE(2, 0x86);
    buffer.copy(buffer, SECTION + 40, SECTION, SECTION + 40);
    if (!virtualOverlap) {
      buffer.writeUInt32LE(0x4000, OPTIONAL + 56);
      buffer.writeUInt32LE(0x3000, SECTION + 40 + 12);
    }
    assert.throws(() => parsePeImports(buffer), virtualOverlap ? /overlapping section RVAs/
      : /overlapping section raw data/);
  }
});

test('validates delay descriptors, terminators, names, and VA arithmetic', () => {
  /** @type {[(buffer: Buffer) => void, RegExp][]} */
  const cases = [
    [(b) => b.writeUInt32LE(3, RAW + DELAY), /attributes/],
    [(b) => directory(b, 13, DELAY, 32), /null descriptor/],
    [(b) => directory(b, 13, DELAY, 63), /null descriptor/],
    [(b) => b.writeUInt32LE(0, RAW + DELAY + 4), /invalid RVA/],
    [(b) => b.writeUInt32LE(0, RAW + DELAY), /name VA/],
  ];
  for (const [mutate, pattern] of cases) {
    const buffer = fixture({ delay: ['USER32.dll'] });
    mutate(buffer);
    assert.throws(() => parsePeImports(buffer), pattern);
  }
  assert.throws(() => checkPeRuntime(fixture({
    delay: ['vcruntime140.dll'], legacyDelay: true,
  })), /Forbidden dynamic runtime/);
});

test('does not truncate large import lists or DLL names', () => {
  const names = Array.from({ length: 200 }, (_, i) => `SYSTEM_${i}.dll`);
  const buffer = fixture({ rawSize: 0x8000 });
  directory(buffer, 1, 0x1000, (names.length + 1) * 20);
  let nameOffset = 0x4000;
  names.push(`${'A'.repeat(1000)}.dll`);
  directory(buffer, 1, 0x1000, (names.length + 1) * 20);
  for (const [i, name] of names.entries()) {
    buffer.writeUInt32LE(RVA + nameOffset, RAW + 0x1000 + i * 20 + 12);
    buffer.write(`${name}\0`, RAW + nameOffset);
    nameOffset += name.length + 1;
  }
  assert.deepEqual(checkPeRuntime(buffer).map(({ dll }) => dll), names);
});

function cli(args) {
  const result = spawnSync(process.execPath, [CLI, ...args], { encoding: 'utf8' });
  assert.ifError(result.error);
  return result;
}

test('CLI requires paths, checks every EXE, and fails for any rejected or unreadable file', (t) => {
  const root = mkdtempSync(join(tmpdir(), 'pe-runtime-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const good = join(root, 'allowed system.exe');
  const bad = join(root, 'runtime.exe');
  const broken = join(root, 'broken.exe');
  const missing = join(root, 'missing.exe');
  writeFileSync(good, fixture({ normal: ['KERNEL32.dll'] }));
  writeFileSync(bad, fixture({ delay: ['MSVCP140.dll'] }));
  writeFileSync(broken, Buffer.from('not a PE'));
  assert.equal(cli([good, good]).status, 0);
  const result = cli([bad, good, broken, missing]);
  assert.equal(result.status, 1);
  assert.match(result.stdout, /PASS .*allowed system\.exe/);
  assert.match(result.stderr, /Forbidden dynamic runtime/);
  assert.match(result.stderr, /Invalid PE/);
  assert.match(result.stderr, /missing\.exe/);
  const empty = cli([]);
  assert.equal(empty.status, 1);
  assert.match(empty.stderr, /Usage:/);
});

test('importing the module has no CLI output, file access, or exit-code side effects', () => {
  const source = `
    import { syncBuiltinESMExports } from 'node:module';
    import fs from 'node:fs/promises';
    fs.readFile = () => { throw new Error('unexpected file read'); };
    syncBuiltinESMExports();
    process.argv = [process.execPath, 'unrelated-entry.mjs', 'missing.exe'];
    process.exitCode = 7;
    await import(${JSON.stringify(new URL('./check-pe-runtime.mjs', import.meta.url).href)});
    if (process.exitCode !== 7) throw new Error('exit code changed');
    process.exitCode = 0;
  `;
  const result = spawnSync(process.execPath, ['--input-type=module', '--eval', source], {
    encoding: 'utf8',
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, '');
  assert.equal(result.stderr, '');
});