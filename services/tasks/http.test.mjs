import test from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { randomBytes, randomUUID } from 'node:crypto';
import { taskServer } from './http.mjs';
import { Queue } from './queue.mjs';
import { worker, generate, authenticate } from './worker.mjs';

const report = () => ({ id: randomUUID(), model: 'text', runAt: 0, prompt: '整理计划' });
async function setup(t, execute) {
  const queue = new Queue(':memory:', randomBytes(32));
  const runner = worker(queue, execute);
  const server = taskServer(queue, runner, new Set(['text']), async token => ['alice', 'bob'].includes(token));
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(async () => {
    server.close();
    await runner.stop();
    queue.close();
  });
  const address = server.address();
  assert.ok(address && typeof address !== 'string');
  const url = `http://127.0.0.1:${address.port}/v1/tasks`;
  function call(body, token = 'alice', path = '', headers = {}) {
    return fetch(url + path, { method: body ? 'POST' : 'GET', body: body && JSON.stringify(body),
      headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', ...headers } });
  }
  return { call, runner };
}

test('client can disconnect; scheduled execution persists and unchanged reports cost zero body bytes', async t => {
  let runs = 0;
  const { call } = await setup(t, async () => { runs++; return '结果'.repeat(4000); });
  const input = { ...report(), runAt: Date.now() + 250 };
  for (let i = 0; i < 2; i++) assert.equal((await (await call(input)).json()).task.status, 'queued');
  await new Promise(resolve => setTimeout(resolve, 1250));
  const res = await call();
  const payload = await res.text();
  const { tasks } = JSON.parse(payload);
  assert.equal(tasks.length, 1);
  assert.equal(tasks[0].result, '结果'.repeat(4000));
  assert.equal(runs, 1);
  assert.ok(!payload.includes('alice'));
  const cached = await call(undefined, 'alice', '', { 'if-none-match': res.headers.get('etag') });
  assert.equal(cached.status, 304);
  assert.equal(await cached.text(), '');
  t.diagnostic(`first list ${Buffer.byteLength(payload)} bytes; unchanged 0 bytes`);
});

test('rejects invalid keys, origins, extra tool fields and oversized inputs; owner isolation', async t => {
  const { call } = await setup(t, async () => 'ok');
  const job = report();
  assert.equal((await call(job, 'invalid')).status, 401);
  assert.equal((await call(job, 'alice', '', { origin: 'https://other.invalid' })).status, 403);
  for (const patch of [{ model: 'other' }, { prompt: '文'.repeat(4001) }, { tools: [] }, { runAt: -1 }]) {
    assert.equal((await call({ ...job, ...patch })).status, 400);
  }
  assert.equal((await call(job)).status, 200);
  assert.equal((await call({ ...job, prompt: '不同' })).status, 409);
  assert.deepEqual(await (await call(undefined, 'bob')).json(), { tasks: [] });
  assert.equal((await call({}, 'bob', `/${job.id}/cancel`)).status, 404);
});

test('bounded concurrency, in-flight cancellation, sanitized failures', async t => {
  const started = [];
  const { call, runner } = await setup(t, ({ task }, signal) => new Promise((resolve, reject) => {
    started.push(task.id);
    if (task.prompt === 'fail') reject(new Error('private upstream text'));
    signal.addEventListener('abort', () => resolve('stale'));
  }));
  const jobs = [report(), report(), { ...report(), prompt: 'fail' }];
  for (const job of jobs) await call(job);
  runner.tick();
  assert.equal(started.length, 2);
  await call({}, 'alice', `/${jobs[0].id}/cancel`);
  runner.tick();
  const { tasks } = await (await call()).json();
  assert.deepEqual(tasks.map(t => t.status), ['failed', 'running', 'cancelled']);
  assert.doesNotMatch(JSON.stringify(tasks), /private|stale/);
});

test('fixed provider, no tools or redirect, partial text never presented as a completed report', async t => {
  t.mock.method(globalThis, 'fetch', async (url, opts) => {
    assert.equal(opts.redirect, 'error');
    if (url === 'https://miniqai.top/v1/auth/key') return Response.json({ valid: true });
    assert.equal(url, 'https://miniqai.top/v1/chat/completions');
    const request = JSON.parse(opts.body);
    assert.equal(request.tools, undefined);
    return Response.json({ choices: [{ finish_reason: 'length', message: { content: 'partial' } }] });
  });
  assert.equal(await authenticate('fixture'), true);
  await assert.rejects(generate({ task: report(), token: 'fixture' }, AbortSignal.timeout(1000)), /Incomplete/);
});
