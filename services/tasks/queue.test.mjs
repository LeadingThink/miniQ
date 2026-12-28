import assert from 'node:assert/strict';
import { randomBytes, randomUUID } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test } from 'node:test';
import { Queue } from './queue.mjs';

const key = randomBytes(32);
const token = 'secret-token-to-encrypt';
const input = (runAt = 0) => ({ id: randomUUID(), prompt: '加密测试🔑', model: 'secret-model', runAt });
const business = status => ({ status, message: /\p{Script=Han}/u });

function queue(t, path = ':memory:', secret = key) {
  const q = new Queue(path, secret);
  t.after(() => q.close());
  return q;
}

function file(t) {
  const dir = mkdtempSync(join(tmpdir(), 'tasks-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return join(dir, 'tasks.db');
}

test('立即任务重试保留首次时间，按用户隔离并检查请求冲突', t => {
  const q = queue(t);
  const req = input();
  const task = q.create('A', token, req, 100);
  assert.deepEqual(task, { ...req, runAt: 100, status: 'queued', result: null, error: null });
  assert.deepEqual(q.create('A', token, req, 200), task);
  for (const change of [{ runAt: 100 }, { prompt: '其他' }, { model: '其他' }]) {
    assert.throws(() => q.create('A', token, { ...req, ...change }), business(409));
  }
  assert.deepEqual(q.list('B'), []);
  assert.throws(() => q.cancel('B', req.id), business(404));
  q.create('B', 'another-token', req, 200);
  assert.equal(q.cancel('B', req.id).status, 'cancelled');
  assert.deepEqual(q.list('A'), [task]);
});

test('按到期时间、创建顺序领取，多个连接不能重复领取', t => {
  const path = file(t);
  const q = queue(t, path);
  const other = queue(t, path);
  const tasks = [300, 200, 200].map(time => q.create('A', token, input(time), 100));
  assert.equal(q.claim(199), null);
  assert.deepEqual(q.claim(200), { owner: 'A', token, task: { ...tasks[1], status: 'running' } });
  assert.equal(other.claim(200).task.id, tasks[2].id);
  assert.equal(other.claim(299), null);
  assert.equal(q.claim(300).task.id, tasks[0].id);
  assert.equal(other.claim(300), null);
});

test('只有执行中任务可写入结果，取消和完成均不可被覆盖', t => {
  const q = queue(t);
  const { id } = q.create('A', token, input());
  assert.equal(q.finish('A', id, { result: '过早' }), false);
  q.claim();
  assert.equal(q.finish('B', id, { result: '越权' }), false);
  for (const invalid of [{}, { result: '结果', error: '错误' }]) {
    assert.throws(() => q.finish('A', id, invalid), business(400));
  }
  const cancelled = q.cancel('A', id);
  assert.equal(cancelled.status, 'cancelled');
  assert.equal(q.finish('A', id, { result: '迟到' }), false);
  assert.deepEqual(q.list('A'), [cancelled]);
  const next = input();
  q.create('A', token, next);
  const { task } = q.claim();
  assert.equal(q.finish('A', next.id, { result: '', error: null }), true);
  assert.equal(q.finish('A', next.id, { error: '迟到' }), false);
  const done = { ...task, status: 'succeeded', result: '' };
  assert.deepEqual(q.cancel('A', next.id), done);
  assert.deepEqual(q.create('A', token, next), done);
});

test('重启仅将执行中任务标记失败，保留排队任务', t => {
  const path = file(t);
  const first = new Queue(path, key);
  const a = first.create('A', token, input());
  const b = first.create('A', token, input());
  first.claim();
  first.close();
  const q = queue(t, path);
  assert.equal(q.recover(), 1);
  assert.equal(q.recover(), 0);
  const failed = q.list('A').find(task => task.id === a.id);
  assert.equal(failed.status, 'failed');
  assert.match(failed.error, /未自动重试/);
  assert.deepEqual(q.claim(), { owner: 'A', token, task: { ...b, status: 'running' } });
  assert.equal(q.claim(), null);
});

test('磁盘不含明文，随机 nonce，认证失败回滚，终态清除 token', t => {
  const path = file(t);
  const q = queue(t, path);
  const db = new DatabaseSync(path);
  t.after(() => db.close());
  const a = q.create('A', token, input());
  const b = q.create('A', token, input());
  const c = q.create('A', token, input());
  const rows = db.prepare('SELECT input, token FROM tasks').all();
  for (const field of ['input', 'token']) {
    const nonces = rows.map(row => {
      const data = row[field];
      assert.ok(data instanceof Uint8Array);
      return data.subarray(0, 12);
    });
    assert.notDeepEqual(nonces[0], nonces[1]);
  }
  assert.equal(readFileSync(path).includes(token), false);
  const wrongKey = queue(t, path, randomBytes(32));
  assert.throws(() => wrongKey.claim());
  assert.equal(q.claim().task.id, a.id);
  assert.throws(() => wrongKey.recover());
  assert.equal(q.stats().running, 1);
  q.finish('A', a.id, { result: '私密结果' });
  q.claim();
  q.finish('A', b.id, { error: '私密错误' });
  q.cancel('A', c.id);
  assert.equal(db.prepare('SELECT count(token) AS n FROM tasks').get().n, 0);
  const bytes = readFileSync(path);
  for (const text of [a.prompt, a.model, '私密结果', '私密错误']) assert.equal(bytes.includes(text), false);
  const tasks = q.list('A');
  assert.equal(tasks.find(task => task.id === a.id).result, '私密结果');
  assert.equal(tasks.find(task => task.id === b.id).error, '私密错误');
});

test('每用户限制 3 个未完成和 10 条记录，终态满 7 天清理', t => {
  t.mock.timers.enable({ apis: ['Date'], now: 1000 });
  const q = queue(t);
  const req = input();
  const a = q.create('A', token, req);
  q.claim();
  const b = q.create('A', token, input());
  const c = q.create('A', token, input());
  assert.throws(() => q.create('A', token, input()), business(429));
  assert.equal(q.create('A', token, req).status, 'running');
  q.finish('A', a.id, { result: '成功' });
  for (let i = 0; i < 7; i++) q.cancel('A', q.create('A', token, input()).id);
  assert.equal(q.list('A').length, 10);
  assert.throws(() => q.create('A', token, input()), business(429));
  const expires = 1000 + 7 * 86400000;
  assert.equal(q.cleanup(expires - 1), 0);
  assert.equal(q.cleanup(expires), 8);
  assert.deepEqual(q.list('A'), [c, b]);
});

test('全局 1000 个未完成任务，释放名额后允许新增', t => {
  const q = queue(t);
  const req = input();
  for (let i = 0; i < 1000; i++) q.create(String(i), token, req);
  q.claim();
  assert.throws(() => q.create('another', token, req), business(429));
  assert.equal(q.create('0', token, req).status, 'running');
  q.cancel('0', req.id);
  assert.equal(q.create('another', token, req).status, 'queued');
});
