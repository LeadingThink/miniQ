import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const source = readFileSync(new URL('./miniq-win7.iss', import.meta.url), 'utf8');
const code = source.slice(source.indexOf('[Code]')).replace(/\{[\s\S]*?\}/g, '');

// Interpret only this deliberately small, structurally checked Pascal subset.
// Changing the production parser/control flow must update this contract, rather
// than leaving a standalone JS reimplementation green after a Pascal regression.
function parseGuard(text = code) {
  const matcher = /function HasSwitch\(const Name: String\): Boolean;\s*var\s*I, Separator: Integer;\s*Argument: String;\s*begin\s*Result := False;\s*for I := 1 to ParamCount do\s*begin\s*Argument := ParamStr\(I\);\s*Separator := Pos\('=', Argument\);\s*if Separator > 0 then Argument := Copy\(Argument, 1, Separator - 1\);\s*if CompareText\(Argument, Name\) = 0 then Result := True;\s*end;\s*end;/;
  assert.match(text, matcher, 'Execute only the checked exact-name, case-insensitive, first-equals parser');
  const guard = /function InitializeSetup\(\): Boolean;\s*var\s*Error: String;\s*begin\s*Result := False;\s*if ([\s\S]*?) then\s*begin\s*Error := '([^']+)';\s*Log\(Error\);\s*SuppressibleMsgBox\(Error, mbCriticalError, MB_OK, IDOK\);\s*Exit;\s*end;\s*Result := True;\s*end;/.exec(text);
  assert.ok(guard, 'Rejection must log/display an error and exit false, without a silent-mode bypass');
  const terms = guard[1].split(/\s+or\s+/).map((term) => {
    const call = /^HasSwitch\('([^']+)'\)$/.exec(term.trim());
    assert.ok(call, `Unexpected guard expression: ${term}`);
    return call[1].toUpperCase();
  });
  assert.deepEqual(terms, ['/CLOSEAPPLICATIONS', '/FORCECLOSEAPPLICATIONS', '/RESTARTAPPLICATIONS', '/LOADINF']);
  assert.match(guard[2], /安装已停止/);
  return (args) => !terms.some((name) => args.some((arg) => arg.split('=', 1)[0].toUpperCase() === name));
}

test('initialization rejects every process-management override including values, case and INF bypass', () => {
  const accepts = parseGuard();
  for (const name of ['/CLOSEAPPLICATIONS', '/FORCECLOSEAPPLICATIONS', '/RESTARTAPPLICATIONS', '/LOADINF']) {
    for (const spelling of [name, name.toLowerCase(), name.slice(0, 5).toLowerCase() + name.slice(5)]) {
      for (const value of ['', '=', '=yes', '=no', '=false', '=0', '="a b.inf"', '=one=two']) {
        const dangerous = spelling + value;
        for (const mode of [[], ['/SILENT'], ['/VERYSILENT', '/SUPPRESSMSGBOXES']]) {
          for (const args of [[dangerous], ['/NOCLOSEAPPLICATIONS', dangerous], [dangerous, '/NOCLOSEAPPLICATIONS']]) {
            assert.equal(accepts([...mode, ...args]), false, JSON.stringify([...mode, ...args]));
          }
        }
      }
    }
  }
  for (const args of [[], ['/NOCLOSEAPPLICATIONS'], ['/nocloseapplications'],
    ['/NOFORCECLOSEAPPLICATIONS', '/NORESTARTAPPLICATIONS', '/NORESTART'],
    ['/VERYSILENT', '/SUPPRESSMSGBOXES', '/NOCLOSEAPPLICATIONS', '/DIR=C:\\miniQ Legacy', '/LOG'],
    ['/DIR=/CLOSEAPPLICATIONS', '/LOG=/RESTARTAPPLICATIONS', '/CLOSEAPPLICATIONSX', '/LOGCLOSEAPPLICATIONS']]) {
    assert.equal(accepts(args), true, JSON.stringify(args));
  }
});

test('parser contract detects unsafe implementation mutations, not only switch literals', () => {
  for (const mutated of [code.replace('Separator > 0', 'Separator = 0'),
    code.replace('Separator - 1', 'Separator'), code.replace('CompareText(Argument, Name)', 'CompareStr(Argument, Name)'),
    code.replace("HasSwitch('/LOADINF')", "HasSwitch('/NOCLOSEAPPLICATIONS')"),
    code.replace('Log(Error);', ''), code.replace('Result := False;\n\t', 'Result := True;\n\t')]) {
    assert.throws(() => parseGuard(mutated), assert.AssertionError);
  }
});

test('CI requires configured ISCC compilation after Inno installation and before packaging', () => {
  const workflow = readFileSync(new URL('../../../.github/workflows/release-win7.yml', import.meta.url), 'utf8');
  const install = workflow.indexOf('- name: Install Inno Setup 6.4.3');
  const compile = workflow.indexOf('- name: Compile installer source contracts with Inno Setup');
  const build = workflow.indexOf('- name: Build Win7 installer');
  assert.ok(install > 0 && compile > install && build > compile);
  assert.match(workflow.slice(install, compile), /"WIN7_ISCC=\$\(Join-Path \$innoDir 'ISCC.exe'\)" >> \$env:GITHUB_ENV/);
  assert.match(workflow.slice(compile, build), /run: node --test apps\/desktop-win7\/installer\/shutdown\.node-test\.mjs/);
});

test('installer disables generic shutdown/restart and force requires interactive confirmation', () => {
  assert.match(source, /^CloseApplications=no$/m);
  assert.match(source, /^RestartApplications=no$/m);
  assert.match(source, /Flags: dontcopy/);
  assert.match(source, /ExtractTemporaryFile\('miniq-install-helper.exe'\)/);
  const silent = source.indexOf('if WizardSilent then');
  const confirm = source.indexOf('if MsgBox(');
  const force = source.indexOf("Arguments + ' --force-confirmed'");
  assert.ok(silent > 0 && confirm > silent && force > confirm);
  assert.match(source, /MB_YESNO or MB_DEFBUTTON2/);
  assert.match(source, /HasSwitch\('\/NOCLOSEAPPLICATIONS'\).*--check-only/);
  assert.doesNotMatch(source, /taskkill|RestartManager|RmShutdown/i);
});

test('compile actual Inno source in a disposable tree, never build application or publish', (t) => {
  const iscc = process.env.WIN7_ISCC || 'ISCC.exe';
  const probe = spawnSync(iscc, ['/?'], { encoding: 'utf8', windowsHide: true });
  if (probe.error?.code === 'ENOENT' && !process.env.WIN7_ISCC) {
    t.skip('ISCC is not installed; Windows CI must run this with WIN7_ISCC');
    return;
  }
  assert.ifError(probe.error);
  const root = mkdtempSync(join(tmpdir(), 'miniq-inno-source-'));
  try {
    mkdirSync(join(root, 'installer'));
    mkdirSync(join(root, 'release'));
    writeFileSync(join(root, 'installer', 'miniq-win7.iss'), source);
    // Files are syntax-check fixtures, not runnable application binaries.
    for (const name of ['miniq-desktop-win7.exe', 'miniq-daemon.exe']) {
      writeFileSync(join(root, 'release', name), 'inno-source-compilation-fixture');
    }
    writeFileSync(join(root, 'README.md'), 'syntax test');
    const result = spawnSync(iscc, [join(root, 'installer', 'miniq-win7.iss')], {
      encoding: 'utf8', windowsHide: true, timeout: 60_000,
    });
    assert.ifError(result.error);
    assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
    assert.ok(existsSync(join(root, 'dist', 'miniq-legacy-win7-setup.exe')));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});