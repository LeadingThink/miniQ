import { createCipheriv, createDecipheriv, randomBytes } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';

const retention = 7 * 24 * 60 * 60 * 1000;

function businessError(status, message) {
  return Object.assign(new Error(message), { status });
}

export class Queue {
  #db;
  #key;

  constructor(path, key) {
    if (!Buffer.isBuffer(key) || key.length !== 32) {
      throw new TypeError('任务加密密钥必须是 32 字节的 Buffer');
    }
    this.#key = Buffer.from(key);
    this.#db = new DatabaseSync(path);
    this.#db.exec(`
      PRAGMA busy_timeout = 5000;
      PRAGMA secure_delete = ON;
      CREATE TABLE IF NOT EXISTS tasks (
        owner TEXT NOT NULL, id TEXT NOT NULL,
        runAt INTEGER NOT NULL, status TEXT NOT NULL,
        input BLOB NOT NULL, token BLOB, output BLOB, endedAt INTEGER,
        PRIMARY KEY (owner, id)
      ) STRICT;
      CREATE INDEX IF NOT EXISTS due_tasks ON tasks(runAt) WHERE status = 'queued';
      CREATE INDEX IF NOT EXISTS task_ends ON tasks(endedAt);
    `);
  }

  #transaction(work) {
    this.#db.exec('BEGIN IMMEDIATE');
    try {
      const value = work();
      this.#db.exec('COMMIT');
      return value;
    } catch (error) {
      this.#db.exec('ROLLBACK');
      throw error;
    }
  }

  // Bind each encrypted value to its owner, task and column.
  #seal({ owner, id }, field, value) {
    const nonce = randomBytes(12);
    const cipher = createCipheriv('aes-256-gcm', this.#key, nonce);
    cipher.setAAD(Buffer.from(JSON.stringify([owner, id, field])));
    const data = cipher.update(JSON.stringify(value), 'utf8');
    return Buffer.concat([nonce, data, cipher.final(), cipher.getAuthTag()]);
  }

  #open(row, field) {
    const data = row[field];
    const decipher = createDecipheriv('aes-256-gcm', this.#key, data.subarray(0, 12));
    decipher.setAAD(Buffer.from(JSON.stringify([row.owner, row.id, field])));
    decipher.setAuthTag(data.subarray(-16));
    const bytes = decipher.update(data.subarray(12, -16));
    return JSON.parse(Buffer.concat([bytes, decipher.final()]).toString('utf8'));
  }

  #task(row, input = this.#open(row, 'input')) {
    const { id, runAt, status } = row;
    const { prompt, model } = input;
    const { result = null, error = null } = row.output ? this.#open(row, 'output') : {};
    return { id, model, prompt, runAt, status, result, error };
  }

  #find(owner, id) {
    return this.#db.prepare('SELECT * FROM tasks WHERE owner = ? AND id = ?').get(owner, id);
  }

  create(owner, token, { id, prompt, model, runAt }, now = Date.now()) {
    return this.#transaction(() => {
      this.cleanup(now);
      const existing = this.#find(owner, id);
      if (existing) {
        const input = this.#open(existing, 'input');
        if (input.prompt !== prompt || input.model !== model || input.runAt !== runAt) {
          throw businessError(409, '任务编号已用于其他请求');
        }
        return this.#task(existing, input);
      }

      const { total, pending } = this.#db.prepare(`
        SELECT count(*) AS total, count(*) FILTER (WHERE endedAt IS NULL) AS pending
        FROM tasks WHERE owner = ?
      `).get(owner);
      if (Number(pending) >= 3) throw businessError(429, '每个用户最多有 3 个未完成任务');
      if (Number(total) >= 10) throw businessError(429, '每个用户最多保留 10 条任务记录');
      const { count } = this.#db.prepare(`
        SELECT count(*) AS count FROM tasks WHERE endedAt IS NULL
      `).get();
      if (Number(count) >= 1000) throw businessError(429, '任务队列已满，请稍后重试');

      const row = { owner, id, runAt: runAt === 0 ? now : runAt, status: 'queued' };
      const input = { prompt, model, runAt };
      this.#db.prepare(`
        INSERT INTO tasks(owner, id, runAt, status, input, token) VALUES (?, ?, ?, ?, ?, ?)
      `).run(owner, id, row.runAt, row.status, this.#seal(row, 'input', input), this.#seal(row, 'token', token));
      return this.#task(row, input);
    });
  }

  list(owner) {
    return this.#db.prepare('SELECT * FROM tasks WHERE owner = ? ORDER BY rowid DESC')
      .all(owner).map(row => this.#task(row));
  }

  // Inputs are immutable; the random per-row nonce distinguishes reused IDs after expiry.
  revision(owner) {
    return this.#db.prepare(`SELECT id, status, hex(substr(input, 1, 12)) AS nonce
      FROM tasks WHERE owner = ? ORDER BY rowid DESC`).all(owner);
  }

  cancel(owner, id) {
    return this.#transaction(() => {
      const row = this.#db.prepare(`
        UPDATE tasks SET status = 'cancelled', endedAt = ?, token = NULL
        WHERE owner = ? AND id = ? AND endedAt IS NULL RETURNING *
      `).get(Date.now(), owner, id) ?? this.#find(owner, id);
      if (!row) throw businessError(404, '任务不存在');
      return this.#task(row);
    });
  }

  claim(now = Date.now()) {
    return this.#transaction(() => {
      const row = this.#db.prepare(`
        UPDATE tasks SET status = 'running' WHERE rowid = (
          SELECT rowid FROM tasks WHERE status = 'queued' AND runAt <= ?
          ORDER BY runAt, rowid LIMIT 1
        ) RETURNING *
      `).get(now);
      return row ? { owner: row.owner, token: this.#open(row, 'token'), task: this.#task(row) } : null;
    });
  }

  finish(owner, id, { result = null, error = null }) {
    if ((result === null) === (error === null)) {
      throw businessError(400, '任务结果和错误必须且只能提供一项');
    }
    const status = error === null ? 'succeeded' : 'failed';
    const output = this.#seal({ owner, id }, 'output', { result, error });
    return this.#db.prepare(`
      UPDATE tasks SET status = ?, output = ?, endedAt = ?, token = NULL
      WHERE owner = ? AND id = ? AND status = 'running'
    `).run(status, output, Date.now(), owner, id).changes === 1;
  }

  recover() {
    return this.#transaction(() => {
      // Check the configured credential before modifying any interrupted job.
      const sample = this.#db.prepare('SELECT owner, id, input FROM tasks LIMIT 1').get();
      if (sample) this.#open(sample, 'input');
      const rows = this.#db.prepare("SELECT owner, id FROM tasks WHERE status = 'running'").all();
      for (const { owner, id } of rows) {
        this.finish(owner, id, { error: '服务重启导致任务中断，为避免重复计费，未自动重试' });
      }
      return rows.length;
    });
  }

  cleanup(now = Date.now()) {
    return this.#db.prepare('DELETE FROM tasks WHERE endedAt <= ?').run(now - retention).changes;
  }

  stats() {
    return this.#db.prepare(`SELECT count(*) FILTER (WHERE status='running') AS running,
      count(*) FILTER (WHERE status='queued') AS queued,
      count(*) FILTER (WHERE status='queued' AND runAt <= ?) AS due,
      count(*) FILTER (WHERE status='failed') AS failedRetained
      FROM tasks`).get(Date.now());
  }

  close() {
    this.#db.close();
    this.#key.fill(0);
  }
}
