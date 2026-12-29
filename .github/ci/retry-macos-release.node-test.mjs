import assert from "node:assert/strict";
import test from "node:test";
import { retryMacRelease } from "./retry-macos-release.mjs";

const allocationError = "The job was not acquired by Runner of type hosted even after multiple attempts";
const queueNotice = "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.";

function simulate({ attempt = 1, conclusion = "failure", mac = {}, linux = "success",
  messages = [allocationError, queueNotice], latest = {} } = {}) {
  const run = { id: 42, run_attempt: attempt, status: "completed", conclusion };
  const jobs = [
    { name: "build (windows-latest)", conclusion: "success" },
    { name: "build (ubuntu-24.04)", conclusion: linux },
    { name: "build (macos-latest)", id: 123, conclusion: "cancelled", runner_id: 0, steps: [], ...mac },
    { name: "publish", conclusion: "skipped" },
  ];
  const requests = [];
  retryMacRelease(run, (path, method = "GET") => {
    if (method !== "GET") return requests.push([method, path]);
    switch (path) {
      case `actions/runs/42/attempts/${attempt}/jobs?per_page=100`:
        return { total_count: jobs.length, jobs };
      case "check-runs/123/annotations?per_page=100":
        return messages.map(message => ({ message }));
      case "actions/workflows/release.yml/runs?branch=main&event=workflow_dispatch&per_page=1":
        return { workflow_runs: [{ ...run, ...latest }] };
      default:
        assert.fail(`Unexpected API request: ${path}`);
    }
  });
  return requests;
}

test("only re-runs the unassigned Mac job, at most three times", () => {
  for (const attempt of [1, 2, 3]) {
    assert.deepEqual(simulate({ attempt }), [["POST", "actions/jobs/123/rerun"]]);
  }
  assert.deepEqual(simulate({ attempt: 4 }), []);
});

test("does not retry a manual cancellation, a capacity notice alone, or a job that started", () => {
  assert.deepEqual(simulate({ conclusion: "cancelled" }), []);
  assert.deepEqual(simulate({ messages: [queueNotice] }), []);
  assert.deepEqual(simulate({ mac: { runner_id: 10 } }), []);
  assert.deepEqual(simulate({ mac: { steps: [{ name: "Set up job" }] } }), []);
});

test("does not retry failures in builds, tests, or other platforms", () => {
  assert.deepEqual(simulate({ mac: { conclusion: "failure" } }), []);
  assert.deepEqual(simulate({ mac: { name: "build (windows-latest)" } }), []);
  assert.deepEqual(simulate({ linux: "failure" }), []);
});

test("ignores stale completion events after another release or manual rerun", () => {
  assert.deepEqual(simulate({ latest: { id: 43 } }), []);
  assert.deepEqual(simulate({ latest: { run_attempt: 2 } }), []);
  assert.deepEqual(simulate({ latest: { status: "queued" } }), []);
});
