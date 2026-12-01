import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const RUNTIME_DLL = /^(?:vcruntime[^/\\]*|msvcp[^/\\]*|msvcr[^/\\]*|ucrtbase|api-ms-win-crt[^/\\]*)\.dll$/i;
const RVA_LIMIT = 0x100000000;

function fail(message) {
  throw new Error(`Invalid PE: ${message}`);
}

function requireRange(buffer, offset, size, label) {
  if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(size)
      || offset < 0 || size < 0 || offset > buffer.length - size) {
    fail(`${label} is outside the file`);
  }
}

function readHeaders(buffer) {
  if (!Buffer.isBuffer(buffer)) throw new TypeError('Expected a Buffer');
  requireRange(buffer, 0, 64, 'DOS header');
  if (buffer.readUInt16LE(0) !== 0x5a4d) fail('missing MZ signature');
  const pe = buffer.readUInt32LE(0x3c);
  if (pe < 64) fail('PE header overlaps DOS header');
  requireRange(buffer, pe, 24, 'PE/COFF header');
  if (buffer.readUInt32LE(pe) !== 0x4550) fail('missing PE signature');
  if (buffer.readUInt16LE(pe + 4) !== 0x8664) fail('expected x64 machine');
  const sectionCount = buffer.readUInt16LE(pe + 6);
  if (sectionCount === 0) fail('no sections');
  const optionalSize = buffer.readUInt16LE(pe + 20);
  const optional = pe + 24;
  requireRange(buffer, optional, optionalSize, 'optional header');
  if (optionalSize < 112) fail('optional header is too short for PE32+');
  if (buffer.readUInt16LE(optional) !== 0x20b) fail('expected PE32+');
  const directoryCount = buffer.readUInt32LE(optional + 108);
  if (directoryCount > Math.floor((optionalSize - 112) / 8)) {
    fail('data directory count exceeds optional header');
  }
  const table = optional + optionalSize;
  requireRange(buffer, table, sectionCount * 40, 'section table');
  const headerSize = buffer.readUInt32LE(optional + 60);
  const imageSize = buffer.readUInt32LE(optional + 56);
  if (headerSize < table + sectionCount * 40 || headerSize > buffer.length
      || headerSize > imageSize) fail('invalid SizeOfHeaders/SizeOfImage');
  return {
    optional, directoryCount, table, sectionCount, headerSize, imageSize,
    imageBase: buffer.readBigUInt64LE(optional + 24),
  };
}

function readSections(buffer, header) {
  const sections = [];
  for (let i = 0; i < header.sectionCount; i += 1) {
    const offset = header.table + i * 40;
    const virtualSize = buffer.readUInt32LE(offset + 8);
    const rva = buffer.readUInt32LE(offset + 12);
    const rawSize = buffer.readUInt32LE(offset + 16);
    const raw = buffer.readUInt32LE(offset + 20);
    const span = Math.max(virtualSize, rawSize);
    if (rva + span > RVA_LIMIT || rva + span > header.imageSize) {
      fail('section virtual range exceeds image');
    }
    if (span && rva < header.headerSize) fail('section overlaps headers');
    if (rawSize) {
      requireRange(buffer, raw, rawSize, 'section raw data');
      if (raw < header.headerSize) fail('section raw data overlaps headers');
    }
    for (const previous of sections) {
      if (span && previous.span && rva < previous.rva + previous.span
          && previous.rva < rva + span) fail('overlapping section RVAs');
      if (rawSize && previous.rawSize && raw < previous.raw + previous.rawSize
          && previous.raw < raw + rawSize) fail('overlapping section raw data');
    }
    sections.push({ rva, raw, rawSize, span });
  }
  return sections;
}

function createRvaReader(buffer, header, sections) {
  function region(rva) {
    if (!Number.isInteger(rva) || rva <= 0 || rva >= header.imageSize) {
      fail(`invalid RVA ${rva}`);
    }
    if (rva < header.headerSize) return { offset: rva, size: header.headerSize - rva };
    const section = sections.find((item) => rva >= item.rva && rva < item.rva + item.span);
    if (!section) fail(`unmapped RVA 0x${rva.toString(16)}`);
    const delta = rva - section.rva;
    if (delta >= section.rawSize) fail('RVA points into unbacked virtual data');
    return { offset: section.raw + delta, size: section.rawSize - delta };
  }
  function range(rva, size) {
    const mapped = region(rva);
    if (!Number.isInteger(size) || size < 0 || rva + size > RVA_LIMIT
        || size > mapped.size) fail('RVA range exceeds its file-backed region');
    requireRange(buffer, mapped.offset, size, 'RVA data');
    return mapped.offset;
  }
  function dllName(rva) {
    const mapped = region(rva);
    const end = buffer.indexOf(0, mapped.offset);
    if (end < 0 || end >= mapped.offset + mapped.size) fail('unterminated DLL name');
    if (end === mapped.offset) fail('empty DLL name');
    for (let i = mapped.offset; i < end; i += 1) {
      const byte = buffer[i];
      if (byte < 0x21 || byte > 0x7e || byte === 47 || byte === 92 || byte === 58) {
        fail('DLL name must be an ASCII basename');
      }
    }
    return buffer.toString('ascii', mapped.offset, end);
  }
  return { range, dllName };
}

function readImportDirectory(buffer, header, reader, index, delay) {
  if (index >= header.directoryCount) return [];
  const entry = header.optional + 112 + index * 8;
  const rva = buffer.readUInt32LE(entry);
  const size = buffer.readUInt32LE(entry + 4);
  if (rva === 0 && size === 0) return [];
  if (rva === 0 || size === 0) fail('inconsistent import directory RVA/size');
  const start = reader.range(rva, size);
  const stride = delay ? 32 : 20;
  const imports = [];
  for (let cursor = 0; cursor + stride <= size; cursor += stride) {
    const descriptor = start + cursor;
    let zero = true;
    for (let field = 0; field < stride; field += 4) {
      if (buffer.readUInt32LE(descriptor + field) !== 0) zero = false;
    }
    if (zero) return imports;
    let nameRva = buffer.readUInt32LE(descriptor + (delay ? 4 : 12));
    if (delay) {
      const attributes = buffer.readUInt32LE(descriptor);
      if (attributes !== 0 && attributes !== 1) fail('unsupported delay import attributes');
      if (attributes === 0) {
        const relative = BigInt(nameRva) - header.imageBase;
        if (relative <= 0n || relative >= BigInt(RVA_LIMIT)) fail('invalid delay import name VA');
        nameRva = Number(relative);
      }
    }
    imports.push({ kind: delay ? 'delay' : 'normal', dll: reader.dllName(nameRva) });
  }
  fail(`${delay ? 'delay' : 'normal'} import directory lacks a complete null descriptor`);
}

/** Parse direct DLL dependencies; does not resolve transitive dependencies or import thunks. */
export function parsePeImports(buffer) {
  const header = readHeaders(buffer);
  const sections = readSections(buffer, header);
  const reader = createRvaReader(buffer, header, sections);
  return [
    ...readImportDirectory(buffer, header, reader, 1, false),
    ...readImportDirectory(buffer, header, reader, 13, true),
  ];
}

/** Throws on malformed PE or any forbidden dynamic C/C++ runtime DLL. */
export function checkPeRuntime(buffer) {
  const imports = parsePeImports(buffer);
  const forbidden = imports.filter(({ dll }) => RUNTIME_DLL.test(dll));
  if (forbidden.length) {
    throw new Error(`Forbidden dynamic runtime imports: ${forbidden
      .map(({ kind, dll }) => `${dll} (${kind})`).join(', ')}`);
  }
  return imports;
}

export async function runCli(paths) {
  if (paths.length === 0) {
    console.error('Usage: node check-pe-runtime.mjs <exe> [<exe> ...]');
    return 1;
  }
  let failed = false;
  for (const path of paths) {
    try {
      const imports = checkPeRuntime(await readFile(path));
      console.log(`PASS ${path} (${imports.length} DLL imports)`);
    } catch (error) {
      failed = true;
      console.error(`FAIL ${path}: ${error.message}`);
    }
  }
  return failed ? 1 : 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = await runCli(process.argv.slice(2));
}