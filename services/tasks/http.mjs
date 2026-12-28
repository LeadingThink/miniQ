import { createServer } from 'node:http';
import { createHash } from 'node:crypto';
import { authenticate } from './worker.mjs';

const origins = new Set(['https://miniqai.top', 'capacitor://localhost', 'https://localhost', 'http://localhost']);
const uuid = '[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}';
const taskId = new RegExp(`^${uuid}$`);
const cancelPath = new RegExp(`^/v1/tasks/(${uuid})/cancel$`);
const digest = value => createHash('sha256').update(value).digest('hex');
const reject = (status, message) => { throw Object.assign(new Error(message), { status }); };

async function input(req, models) {
  if (!/^application\/json(?:;|$)/i.test(req.headers['content-type'] ?? '')) reject(415, '请使用 JSON');
  const chunks = [];
  let size = 0;
  for await (const chunk of req.iterator({ destroyOnReturn: false })) {
    size += chunk.length;
    if (size > 80 * 1024) reject(413, '任务内容过长');
    chunks.push(chunk);
  }
  let value;
  try { value = JSON.parse(Buffer.concat(chunks).toString()); }
  catch { reject(400, '请求格式错误'); }
  const { id, model, prompt, runAt } = value ?? {};
  if (typeof id !== 'string' || !taskId.test(id) || typeof prompt !== 'string' || !prompt.trim()
      || Buffer.byteLength(prompt) > 12000 || !Number.isSafeInteger(runAt) || runAt < 0
      || runAt > Date.now() + 7 * 86400000 || Object.keys(value).length !== 4) reject(400, '请检查任务内容和时间');
  if (!models.has(model)) reject(400, '该模型暂不支持后台任务');
  return { id, model, prompt, runAt };
}

export function taskServer(queue, worker, models, verify = authenticate) {
  const requests = new Map();
  let minute = 0, count = 0, verifying = 0;
  const stats = { requests: 0, notModified: 0, responseBytes: 0, errors: 0 };
  const server = createServer({ requestTimeout: 15000, headersTimeout: 10000 }, async (req, res) => {
    res.setHeader('content-type', 'application/json; charset=utf-8');
    res.setHeader('cache-control', 'no-store');
    const reply = (code, payload) => {
      if (code >= 400) stats.errors++;
      if (code === 304) stats.notModified++;
      stats.responseBytes += Buffer.byteLength(payload);
      res.writeHead(code).end(payload);
    };
    try {
      // Only the two /v1/tasks routes are forwarded by the reverse proxy.
      if (req.url === '/health' && req.method === 'GET') return reply(200, JSON.stringify({ ...stats, ...queue.stats() }));
      stats.requests++;
      const cancel = cancelPath.exec(req.url);
      if (!cancel && req.url !== '/v1/tasks') reject(404, '未找到接口');
      const origin = req.headers.origin;
      if (origin) {
        if (!origins.has(origin)) reject(403, '来源不支持');
        res.setHeader('vary', 'Origin');
        res.setHeader('access-control-allow-origin', origin);
        res.setHeader('access-control-allow-methods', 'GET, POST');
        res.setHeader('access-control-allow-headers', 'Authorization, Content-Type, If-None-Match');
        res.setHeader('access-control-expose-headers', 'ETag');
        res.setHeader('access-control-max-age', '600');
      }
      if (req.method === 'OPTIONS') return reply(204, '');
      if (req.method !== 'POST' && (cancel || req.method !== 'GET')) reject(405, '不支持该操作');
      const token = /^Bearer ([!-~]{1,512})$/.exec(req.headers.authorization ?? '')?.[1];
      if (!token) reject(401, '请先配置 Key');
      const owner = digest(token);
      const now = Math.floor(Date.now() / 60000);
      if (minute !== now) { minute = now; requests.clear(); count = 0; }
      const used = requests.get(owner) ?? 0;
      if (++count > 1200 || used >= 60 || verifying >= 16) reject(429, '请求过多，请稍后重试');
      requests.set(owner, used + 1);
      verifying++;
      let valid;
      try { valid = await verify(token); } finally { verifying--; }
      if (!valid) reject(401, '请检查 Key 是否有效');
      if (cancel) return reply(200, JSON.stringify({ task: worker.cancel(owner, cancel[1]) }));
      if (req.method === 'POST') {
        const body = await input(req, models);
        const task = queue.create(owner, token, body);
        return reply(200, JSON.stringify({ task }));
      }
      const tag = `"${digest(JSON.stringify(queue.revision(owner)))}"`;
      res.setHeader('etag', tag);
      if (req.headers['if-none-match'] === tag) return reply(304, '');
      reply(200, JSON.stringify({ tasks: queue.list(owner) }));
    } catch (err) {
      if ([400, 401, 403, 404, 405, 409, 413, 415, 429].includes(err?.status)) {
        return reply(err.status, JSON.stringify({ error: err.message }));
      }
      reply(503, JSON.stringify({ error: '任务服务暂不可用' }));
    }
  });
  server.maxConnections = 128;
  server.setTimeout(30000);
  return server;
}
