import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const MAX_ATTEMPTS = 4; // Initial dispatch plus up to three re-runs of the Mac job.

function github(path, method = "GET") {
  const result = execFileSync("gh", ["api", "--method", method, `repos/{owner}/{repo}/${path}`], {
    encoding: "utf8",
  });
  if (method === "GET") return JSON.parse(result);
}

export function retryMacRelease(run, api = github) {
  if (run.conclusion !== "failure" || run.run_attempt >= MAX_ATTEMPTS) {
    return "Not an eligible release attempt.";
  }

  const { jobs, total_count } = api(`actions/runs/${run.id}/attempts/${run.run_attempt}/jobs?per_page=100`);
  const failed = jobs.filter(job => !["success", "skipped"].includes(job.conclusion));
  if (total_count !== jobs.length || failed.length !== 1) return "Other jobs need attention.";

  const [mac] = failed;
  if (mac.name !== "build (macos-latest)" || mac.conclusion !== "cancelled" ||
      mac.runner_id !== 0 || mac.steps.length !== 0) {
    return "No unassigned Mac job.";
  }

  const annotations = api(`check-runs/${mac.id}/annotations?per_page=100`);
  if (!annotations.some(({ message }) => message.includes("The job was not acquired by Runner of type hosted"))) {
    return "No hosted runner allocation error.";
  }

  // Don't restart an older release after a new dispatch or a manual retry.
  const { workflow_runs: [latest] } = api(
    "actions/workflows/release.yml/runs?branch=main&event=workflow_dispatch&per_page=1",
  );
  if (latest?.id !== run.id || latest.run_attempt !== run.run_attempt ||
      latest.status !== "completed" || latest.conclusion !== "failure") {
    return "Release superseded.";
  }

  // GitHub also re-evaluates dependent jobs (publish), preserving successful siblings.
  api(`actions/jobs/${mac.id}/rerun`, "POST");
  return `Requested Mac attempt ${run.run_attempt + 1}/${MAX_ATTEMPTS} for ${run.html_url}`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { workflow_run } = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
  console.log(retryMacRelease(workflow_run));
}
