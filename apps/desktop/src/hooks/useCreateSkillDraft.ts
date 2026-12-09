import { useEffect, useRef, useState } from "react";
import { errorMessage } from "../errorMessage";
import type { RpcClient } from "../rpc";
import { bounded, waitForSkillJob, type SkillJob } from "../skillJobs";

export interface SkillCheck { id: string; level: "ok" | "warning" | "error"; message: string }
export interface SkillValidation { valid: boolean; name: string | null; existingSkill: boolean; checks: SkillCheck[] }
interface CreatedDraft { content: string; name: string; description: string; validation: SkillValidation }
type Phase = "describe" | "generating" | "review" | "saving";
interface CheckedDraft { content: string; validation: SkillValidation | null; error: string | null }

function useDraftValidation(client: RpcClient, content: string, reviewing: boolean) {
  const [checked, setChecked] = useState<CheckedDraft | null>(null);
  useEffect(() => {
    if (!reviewing) return;
    let active = true;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      void client.call<SkillValidation>("skill.validate", { content }, { signal: controller.signal })
        .then((validation) => {
          if (active) setChecked({ content, validation, error: null });
        })
        .catch((cause) => {
          if (active) setChecked({ content, validation: null, error: errorMessage(cause) });
        });
    }, 300);
    return () => {
      active = false;
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [client, content, reviewing]);
  const current = checked?.content === content ? checked : null;
  return { validation: current?.validation ?? null, validationError: current?.error ?? null, setChecked };
}

export function useCreateSkillDraft(client: RpcClient, onSaved: (name: string) => void) {
  const [phase, setPhase] = useState<Phase>("describe");
  const [goal, setGoal] = useState("");
  const [name, setName] = useState("");
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const generation = useRef<AbortController | null>(null);
  const { validation, validationError, setChecked } = useDraftValidation(client, draft, phase === "review");

  useEffect(() => () => generation.current?.abort(), [client]);

  const generate = async () => {
    if (phase === "generating") return;
    generation.current?.abort();
    const controller = new AbortController();
    generation.current = controller;
    const deadline = Date.now() + 180_000;
    setError(null);
    setChecked(null);
    setPhase("generating");
    try {
      const job = await bounded(client.call<SkillJob<CreatedDraft>>("skill.create", {
        goal: goal.trim(), ...(name.trim() ? { name: name.trim() } : {}),
      }, { signal: controller.signal }), deadline, controller.signal);
      const created = await waitForSkillJob<CreatedDraft>(client, { jobId: job.id }, deadline, controller.signal);
      if (controller.signal.aborted) return;
      if (typeof created.content !== "string" || !created.content.trim() || !created.validation) {
        throw new Error("任务未返回完整的技能草稿，请重新生成。");
      }
      setDraft(created.content);
      setChecked({ content: created.content, validation: created.validation, error: null });
      setPhase("review");
    } catch (cause) {
      if (controller.signal.aborted) return;
      setError(errorMessage(cause));
      setPhase("describe");
    }
  };

  const save = async () => {
    if (phase !== "review" || !validation?.valid || !draft.trim()) return;
    setError(null);
    setPhase("saving");
    try {
      const saved = await client.call<{ name: string }>("skill.save", { content: draft });
      onSaved(saved.name);
    } catch (cause) {
      setError(errorMessage(cause));
      setPhase("review");
    }
  };

  return {
    phase, goal, name, draft, validation, error: error ?? validationError,
    setGoal, setName, generate, save,
    editDraft: (content: string) => { setError(null); setChecked(null); setDraft(content); },
    describe: () => { setPhase("describe"); setChecked(null); setError(null); },
  };
}
