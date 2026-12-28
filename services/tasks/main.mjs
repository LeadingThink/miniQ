import { readFileSync } from 'node:fs';
import { Queue } from './queue.mjs';
import { taskServer } from './http.mjs';
import { worker, generate } from './worker.mjs';

process.umask(0o077);
const models = new Set((process.env.TASK_MODELS ?? '').split(',').map(s => s.trim()).filter(Boolean));
if (!models.size) throw new Error('TASK_MODELS must list enabled text models');
const key = readFileSync(`${process.env.CREDENTIALS_DIRECTORY}/task-key`);
const queue = new Queue('tasks.sqlite', key);
key.fill(0);
let runner;
const server = taskServer(queue, { cancel: (owner, id) => runner.cancel(owner, id) }, models);
// Acquire the singleton listener before recovering past executions.
server.listen(9211, '127.0.0.1', () => {
  runner = worker(queue, (job, signal) => {
    if (!models.has(job.task.model)) throw new Error('Model disabled');
    return generate(job, signal);
  });
});
async function shutdown() {
  const drained = new Promise(resolve => server.close(resolve));
  await Promise.all([drained, runner?.stop()]);
  queue.close();
}
process.once('SIGTERM', shutdown);
process.once('SIGINT', shutdown);
