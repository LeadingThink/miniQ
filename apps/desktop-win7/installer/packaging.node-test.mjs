import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const read = (relative) => readFileSync(new URL(relative, import.meta.url), 'utf8');
const build = read('./build-win7.ps1');
const installer = read('./miniq-win7.iss');
const workflow = read('../../../.github/workflows/release-win7.yml');
const manifest = read('../Cargo.toml');
const platform = read('../src/platform.rs');
const library = read('../src/lib.rs');
const flagsName = 'CARGO_TARGET_X86_64_WIN7_WINDOWS_MSVC_RUSTFLAGS';

// Match executable lines, not commented-out examples of the required policy.
const psSource = build.replace(/^\s*#.*$/gm, '');
const rustSource = (source) => source.replace(/\/\/[^\n]*/g, '');
const section = (source, name) => {
  const sections = [...source.matchAll(/^\[([^\]\r\n]+)\]\s*$/gm)];
  const index = sections.findIndex((entry) => entry[1] === name);
  assert.notEqual(index, -1, `Missing section [${name}]`);
  const entry = sections[index];
  return source.slice(entry.index + entry[0].length, sections[index + 1]?.index);
};

test('Win7 target is allowlisted and both builds share locked build-std arguments', () => {
  assert.match(psSource, /\[ValidateSet\("x86_64-win7-windows-msvc"\)\]\s*\[string\]\$Target\s*=\s*"x86_64-win7-windows-msvc"/);
  assert.match(psSource, /\$BuildArgs\s*=\s*@\("\+\$Toolchain",\s*"build",\s*"--locked",\s*"-Z",\s*"build-std",\s*"--target",\s*\$Target,\s*"--profile",\s*\$CargoProfile\)/);
  const builds = psSource.match(/^\s*& cargo\b[^\r\n]*/gm) ?? [];
  assert.equal(builds.length, 2, 'Exactly the client and daemon must be built');
  for (const command of builds) assert.match(command, /& cargo @BuildArgs --manifest-path/);
  assert.match(builds[0], /\(Join-Path \$Root "Cargo.toml"\) --target-dir \$HostTargetDir\s*$/);
  assert.match(builds[1], /\(Join-Path \$Repo "Cargo.toml"\) --target-dir \$DaemonTargetDir --package miniq-daemon --no-default-features\s*$/);
  assert.match(psSource, /\$HostBinaryDir\s*=\s*Join-Path \(Join-Path \$HostTargetDir \$Target\) \$Profile/);
  assert.match(psSource, /\$DaemonBinaryDir\s*=\s*Join-Path \(Join-Path \$DaemonTargetDir \$Target\) \$Profile/);
});

test('static CRT is target scoped, inherited conflicts are rejected, and flags are restored', () => {
  assert.ok(psSource.includes(`$FlagsName = "${flagsName}"`));
  assert.match(psSource, /\$PreviousFlags\s*=\s*\[Environment\]::GetEnvironmentVariable\(\$FlagsName,\s*"Process"\)/);
  assert.match(psSource, /try\s*\{\s*\[Environment\]::SetEnvironmentVariable\(\$FlagsName,\s*"-C target-feature=\+crt-static",\s*"Process"\)/);
  assert.match(psSource, /if\s*\(\$env:RUSTFLAGS\s+-or\s+\$env:CARGO_ENCODED_RUSTFLAGS\)\s*\{\s*throw\s+"[^"\r\n]+"\s*\}/);
  assert.ok(psSource.indexOf('if ($env:RUSTFLAGS') < psSource.indexOf('& cargo'), 'Reject overrides before building');
  assert.match(psSource, /finally\s*\{\s*\[Environment\]::SetEnvironmentVariable\(\$FlagsName,\s*\$PreviousFlags,\s*"Process"\)\s*\}/);
  assert.doesNotMatch(psSource, /\$env:(?:RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS)\s*=/i);
  assert.doesNotMatch(psSource, /SetEnvironmentVariable\([^\r\n]*"(?:User|Machine)"/i);
});

// Parsing is the only PowerShell operation: never dot-source or invoke the build script.
test('PowerShell AST: both builds and conflict guard are inside one restoring try/finally', {
  skip: process.platform !== 'win32' ? 'Windows PowerShell Parser requires Windows' : false,
}, () => {
  const path = fileURLToPath(new URL('./build-win7.ps1', import.meta.url));
  const parser = `
$ErrorActionPreference = 'Stop'
$tokens = $null
$parseErrors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile('${path.replaceAll("'", "''")}', [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count -gt 0) {
    [Console]::Error.WriteLine(($parseErrors | Out-String))
    exit 1
}
$nodes = @($ast.FindAll({ param($node)
    $node -is [System.Management.Automation.Language.CommandAst] -or
    $node -is [System.Management.Automation.Language.TryStatementAst] -or
    $node -is [System.Management.Automation.Language.IfStatementAst] -or
    $node -is [System.Management.Automation.Language.ThrowStatementAst] -or
    $node -is [System.Management.Automation.Language.InvokeMemberExpressionAst]
}, $true) | ForEach-Object {
    $entry = [ordered]@{
        type = $_.GetType().Name
        text = $_.Extent.Text
        start = $_.Extent.StartOffset
        end = $_.Extent.EndOffset
    }
    if ($_ -is [System.Management.Automation.Language.TryStatementAst]) {
        $entry.bodyStart = $_.Body.Extent.StartOffset
        $entry.bodyEnd = $_.Body.Extent.EndOffset
        $entry.finallyText = $_.Finally.Extent.Text
        $entry.catchCount = $_.CatchClauses.Count
    }
    [pscustomobject]$entry
})
ConvertTo-Json -InputObject $nodes -Depth 5 -Compress
`;
  const result = spawnSync('powershell.exe', [
    '-NoProfile', '-NonInteractive', '-EncodedCommand', Buffer.from(parser, 'utf16le').toString('base64'),
  ], { encoding: 'utf8', windowsHide: true, timeout: 15_000, maxBuffer: 1024 * 1024 });
  assert.ifError(result.error);
  assert.equal(result.status, 0, `PowerShell syntax/Parser failure: ${result.stderr}`);
  const nodes = JSON.parse(result.stdout.replace(/^\uFEFF/, '').trim());
  const commands = nodes.filter((node) => node.type === 'CommandAst');
  const builds = commands.filter((node) => /^&\s+cargo\s/.test(node.text));
  assert.equal(builds.length, 2);
  const restoringTry = nodes.filter((node) => node.type === 'TryStatementAst'
    && builds.every((command) => command.start > node.bodyStart && command.end < node.bodyEnd));
  assert.equal(restoringTry.length, 1, 'Both cargo commands must be in the same try body');
  const scope = restoringTry[0];
  assert.equal(scope.catchCount, 0, 'Build errors must not be swallowed');
  assert.match(scope.finallyText, /^\{\s*\[Environment\]::SetEnvironmentVariable\(\$FlagsName,\s*\$PreviousFlags,\s*"Process"\)\s*\}$/);
  const inside = (node) => node.start > scope.bodyStart && node.end < scope.bodyEnd;
  const setters = nodes.filter((node) => node.type === 'InvokeMemberExpressionAst'
    && /::SetEnvironmentVariable\(/.test(node.text) && inside(node));
  assert.equal(setters.length, 1);
  assert.match(setters[0].text, /\(\$FlagsName,\s*"-C target-feature=\+crt-static",\s*"Process"\)/);
  assert.ok(setters[0].end < builds[0].start);
  const guard = nodes.find((node) => node.type === 'IfStatementAst' && inside(node)
    && /^if\s*\(\$env:RUSTFLAGS\s+-or\s+\$env:CARGO_ENCODED_RUSTFLAGS\)/.test(node.text));
  assert.ok(guard, 'Both override variables must be guarded in the try body');
  assert.ok(nodes.some((node) => node.type === 'ThrowStatementAst'
    && node.start > guard.start && node.end < guard.end));
  assert.ok(guard.end < builds[0].start);
  for (const command of builds) {
    assert.ok(nodes.some((node) => node.type === 'IfStatementAst' && inside(node)
      && node.start > command.end
      && node.end < (builds.find((next) => next.start > command.end)?.start ?? scope.bodyEnd)
      && /^if\s*\(\$LASTEXITCODE -ne 0\)\s*\{\s*throw\b/.test(node.text)),
    'Every native build must fail closed on nonzero exit');
  }
});

test('PE validator checks both target-specific executables before staging or Inno Setup', () => {
  const check = /^& node \(Join-Path \$PSScriptRoot "check-pe-runtime\.mjs"\) \(Join-Path \$HostBinaryDir "miniq-desktop-win7\.exe"\) \(Join-Path \$DaemonBinaryDir "miniq-daemon\.exe"\)\s*$/m.exec(psSource);
  assert.ok(check, 'Check the exact client and daemon binaries, not a directory or only one executable');
  const after = psSource.slice(check.index + check[0].length);
  assert.match(after, /^\s*if \(\$LASTEXITCODE -ne 0\) \{ throw "[^"\r\n]+" \}/);
  const packaging = [...psSource.matchAll(/^\s*(?:New-Item|Copy-Item|& \$InnoSetup)\b[^\r\n]*/gm)];
  assert.equal(packaging.length, 4, 'One staging directory, two copies and one installer invocation');
  for (const command of packaging) assert.ok(command.index > check.index, 'Validation precedes every packaging operation');
  assert.match(after, /Copy-Item \(Join-Path \$HostBinaryDir "miniq-desktop-win7\.exe"\) \$ReleaseDir -Force/);
  assert.match(after, /Copy-Item \(Join-Path \$DaemonBinaryDir "miniq-daemon\.exe"\) \$ReleaseDir -Force/);
  assert.match(after, /& \$InnoSetup \(Join-Path \$PSScriptRoot "miniq-win7\.iss"\)/);
});

test('CI runs packaging and validator tests before static-CRT client tests and packaging', () => {
  const source = workflow.replace(/^\s*#.*$/gm, '');
  assert.match(source, /WIN7_TARGET:\s*x86_64-win7-windows-msvc\s*$/m);
  assert.match(source, new RegExp(`${flagsName}:\\s*'-C target-feature=\\+crt-static'`));
  const jobEnv = /\n    env:\n([\s\S]*?)\n    steps:/.exec(source);
  assert.ok(jobEnv, 'Static CRT must be configured at build-job scope, including cargo test');
  assert.ok(jobEnv[1].includes(flagsName));
  const contractRun = /run:\s*node --test apps\/desktop-win7\/installer\/\*\.node-test\.mjs\s*$/m.exec(source);
  assert.ok(contractRun, 'The glob must include both packaging and PE validator test files');
  const clientTest = /working-directory: apps\/desktop-win7\s+run: cargo \+\$env:WIN7_TOOLCHAIN test --locked -Z build-std --target \$env:WIN7_TARGET/.exec(source);
  assert.ok(clientTest);
  const packageBuild = /run: \.\/installer\/build-win7\.ps1 -Toolchain \$env:WIN7_TOOLCHAIN -Target \$env:WIN7_TARGET -InnoSetup \$env:WIN7_ISCC/.exec(source);
  assert.ok(packageBuild);
  assert.ok(contractRun.index < clientTest.index && clientTest.index < packageBuild.index);
  assert.match(source, /shared-key:\s*win7-msvc-static-crt-[^\s]+/);
});

test('installer uses opt-in Notepad with an explicit executable and quoted README argument', () => {
  const source = installer.replace(/^\s*;.*$/gm, '');
  assert.doesNotMatch(source, /\bisreadme\b/i, 'Do not invoke the default Markdown association');
  const files = section(source, 'Files');
  assert.match(files, /Source: "\.\.\\release\\\{#AppExeName\}"; DestDir: "\{app\}"/);
  assert.match(files, /Source: "\.\.\\release\\miniq-daemon\.exe"; DestDir: "\{app\}"/);
  assert.match(files, /Source: "\.\.\\README\.md"; DestDir: "\{app\}"; Flags: ignoreversion\s*$/m);
  const runs = section(source, 'Run').split(/\r?\n/).filter((line) => line.trim());
  const readmeRuns = runs.filter((line) => /README\.md/i.test(line));
  assert.equal(readmeRuns.length, 1);
  const readme = readmeRuns[0];
  assert.match(readme, /^Filename: "\{sys\}\\notepad\.exe";/);
  assert.match(readme, /; Parameters: """\{app\}\\README\.md""";/);
  assert.match(readme, /; Flags: postinstall skipifsilent unchecked\s*$/);
  assert.ok(runs.some((line) => /^Filename: "\{app\}\\\{#AppExeName\}"; Parameters: "--check-runtime";/.test(line)));
});

test('legacy host is an independent workspace without WebView2, CEF or modern Tauri dependencies', () => {
  const cargo = manifest.replace(/^\s*#.*$/gm, '');
  assert.match(cargo, /^\[workspace\]\s*$/m);
  assert.equal(section(cargo, 'workspace').trim(), '', 'The legacy crate owns an independent empty workspace');
  assert.doesNotMatch(cargo, /\bworkspace\s*=\s*true\b/);
  for (const source of [cargo, rustSource(platform), rustSource(library)]) {
    assert.doesNotMatch(source, /webview2|\bcef(?:[-_\w]*)?\b|\btauri(?:[-_\w]*)?\b/i);
  }
  assert.match(rustSource(library), /pub mod platform;/);
  assert.match(rustSource(library), /pub const PRODUCT_ID:\s*&str\s*=\s*"com\.leadingthink\.miniq\.win7";/);
  assert.match(rustSource(library), /pub const DATA_DIRECTORY_NAME:\s*&str\s*=\s*"miniq-win7";/);
});

test('unprovisioned platform advertises no browser or unsupported automation', () => {
  const source = rustSource(platform);
  assert.match(source, /pub enum BrowserEngine\s*\{\s*Unavailable,?\s*\}/);
  const capability = /pub const fn unprovisioned\(\) -> Self\s*\{\s*Self\s*\{([^{}]*)\}\s*\}/.exec(source);
  assert.ok(capability, 'Check the implementation, not just the Rust test expectations');
  const fields = Object.fromEntries(capability[1].split(',').map((field) => field.trim())
    .filter(Boolean).map((field) => {
      const match = /^(\w+):\s*(.+)$/.exec(field);
      assert.ok(match, `Unexpected capability initializer: ${field}`);
      return [match[1], match[2]];
    }));
  assert.deepEqual(fields, {
    browser_engine: 'BrowserEngine::Unavailable',
    screen_capture: 'false',
    pointer_input: 'false',
    keyboard_input: 'false',
    toast_notifications: 'false',
    auto_update: 'false',
  });
});