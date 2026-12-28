const api = 'https://miniqai.top/v1';

async function oneApi(path, token, signal, body) {
  const response = await fetch(api + path, {
    method: body ? 'POST' : 'GET', redirect: 'error', signal,
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
    body: body && JSON.stringify(body),
  });
  if (!response.ok) {
    await response.body?.cancel();
    if (response.status === 401 || response.status === 403) return null;
    throw new Error('OneAPI unavailable');
  }
  const chunks = [];
  let bytes = 0;
  for await (const chunk of response.body) {
    bytes += chunk.length;
    if (bytes > 512 * 1024) throw new Error('Response too large');
    chunks.push(chunk);
  }
  return JSON.parse(Buffer.concat(chunks).toString());
}

export async function authenticate(token) {
  const identity = await oneApi('/auth/key', token, AbortSignal.timeout(8000));
  return identity?.valid === true;
}

export async function generate({ task, token }, signal) {
  const data = await oneApi('/chat/completions', token, signal, {
    model: task.model, stream: false, max_tokens: 4096,
    messages: [
      { role: 'system', content: `现在是 ${new Date().toISOString()}。仅根据提供的材料与已有知识完成文字任务。无法联网或操作外部应用，不得声称已执行外部动作。` },
      { role: 'user', content: task.prompt },
    ],
  });
  const answer = data?.choices?.[0];
  const text = answer?.message?.content;
  if (answer?.finish_reason !== 'stop' || typeof text !== 'string' || !text.trim() || Buffer.byteLength(text) > 65536) {
    throw new Error('Incomplete response');
  }
  return text;
}

export function worker(queue, execute = generate, concurrency = 2) {
  const active = new Map();
  let stopped = false;
  let nextCleanup = 0;
  queue.recover();

  async function run(job, controller) {
    const { owner, task } = job;
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(120000)]);
    let outcome;
    try {
      const result = await execute(job, signal);
      signal.throwIfAborted();
      outcome = { result, error: null };
    } catch {
      outcome = { result: null, error: signal.aborted ? '执行中断，未自动重试' : '模型未完成任务，请检查余额和模型权限' };
    }
    queue.finish(owner, task.id, outcome);
  }

  function tick() {
    if (stopped) return;
    if (Date.now() >= nextCleanup) {
      queue.cleanup();
      nextCleanup = Date.now() + 60000;
    }
    while (active.size < concurrency) {
      const job = queue.claim();
      if (!job) break;
      const id = `${job.owner}:${job.task.id}`;
      const controller = new AbortController();
      const done = run(job, controller).finally(() => active.delete(id));
      active.set(id, { controller, done });
    }
  }
  const timer = setInterval(tick, 1000);
  tick();
  return {
    tick,
    cancel(owner, id) {
      const task = queue.cancel(owner, id);
      active.get(`${owner}:${id}`)?.controller.abort();
      return task;
    },
    async stop() {
      stopped = true;
      clearInterval(timer);
      const jobs = [...active.values()];
      for (const job of jobs) job.controller.abort();
      await Promise.all(jobs.map(job => job.done));
    },
  };
}
