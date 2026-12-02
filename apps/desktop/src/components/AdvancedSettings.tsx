import { Bot, Clock3 } from "lucide-react";
import { useEffect, useState } from "react";
import { errorMessage } from "../errorMessage";
import type { RpcClient } from "../rpc";
import { Switch } from "./ui/Switch";

const DEFAULT_MAX_SUBAGENTS = 8;
const MAX_SUBAGENTS_LIMIT = 32;
const DEFAULT_QUESTION_TIMEOUT_MINUTES = 3;
const MIN_QUESTION_TIMEOUT_MINUTES = 3;
const MAX_QUESTION_TIMEOUT_MINUTES = 30;

interface AgentPreferencesView {
  agentPreferences?: { maxSubagents?: number };
  questionPreferences?: { autoContinueEnabled?: boolean; questionTimeoutMinutes?: number };
}

export function AdvancedSettings({ client, onClose }: { client: RpcClient; onClose: () => void }) {
  const [maxSubagents, setMaxSubagents] = useState(DEFAULT_MAX_SUBAGENTS);
  const [autoContinueEnabled, setAutoContinueEnabled] = useState(false);
  const [questionTimeoutMinutes, setQuestionTimeoutMinutes] = useState(DEFAULT_QUESTION_TIMEOUT_MINUTES);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void client.call<AgentPreferencesView>("settings.get")
      .then((settings) => {
        const value = settings.agentPreferences?.maxSubagents;
        if (!cancelled && Number.isInteger(value) && value! >= 1 && value! <= MAX_SUBAGENTS_LIMIT) {
          setMaxSubagents(value!);
        }
        const timeout = settings.questionPreferences?.questionTimeoutMinutes;
        if (!cancelled) setAutoContinueEnabled(settings.questionPreferences?.autoContinueEnabled === true);
        if (!cancelled && Number.isInteger(timeout)
          && timeout! >= MIN_QUESTION_TIMEOUT_MINUTES && timeout! <= MAX_QUESTION_TIMEOUT_MINUTES) {
          setQuestionTimeoutMinutes(timeout!);
        }
      })
      .catch((error) => { if (!cancelled) setStatus(`读取设置失败：${errorMessage(error)}`); })
      .finally(() => { if (!cancelled) setLoading(false); });
    return () => { cancelled = true; };
  }, [client]);

  const save = async () => {
    setSaving(true);
    setStatus(null);
    try {
      await client.call("settings.update", {
        agentPreferences: { maxSubagents },
        questionPreferences: { autoContinueEnabled, questionTimeoutMinutes },
      });
      onClose();
    } catch (error) {
      setStatus(`保存失败：${errorMessage(error)}`);
    } finally {
      setSaving(false);
    }
  };

  return <section className="settings-section">
    <div className="settings-section-title">
      <Bot size={15} />
      <span>子 Agent</span>
    </div>
    <label htmlFor="max-subagents">
      最多子 Agent 数量
      <input
        id="max-subagents"
        type="number"
        min={1}
        max={MAX_SUBAGENTS_LIMIT}
        step={1}
        value={maxSubagents}
        disabled={loading || saving}
        onChange={(event) => {
          const value = Number(event.target.value);
          if (Number.isInteger(value) && value >= 1 && value <= MAX_SUBAGENTS_LIMIT) setMaxSubagents(value);
        }}
      />
      <small>限制每个会话同时运行的子 Agent 总数。只读任务仍可并行；共享资源和写操作继续顺序执行。</small>
    </label>
    <div className="settings-section-title">
      <Clock3 size={15} />
      <span>确认问题</span>
    </div>
    <div className="question-auto-continue">
      <label htmlFor="question-auto-continue">超时自动继续</label>
      <div className="question-auto-continue-row">
        <small id="question-auto-continue-description">默认关闭：一直等待用户回答。开启后，仅在完全访问模式下按设定时间采用默认方案继续。修改后对新问题生效。</small>
        <Switch
          id="question-auto-continue"
          label="超时自动继续"
          describedBy="question-auto-continue-description"
          checked={autoContinueEnabled}
          disabled={loading || saving}
          onChange={setAutoContinueEnabled}
        />
      </div>
    </div>
    <label className="question-timeout-field" htmlFor="question-timeout-minutes">
      自动继续等待时间（分钟）
      <input
        id="question-timeout-minutes"
        type="number"
        min={MIN_QUESTION_TIMEOUT_MINUTES}
        max={MAX_QUESTION_TIMEOUT_MINUTES}
        step={1}
        list="question-timeout-presets"
        value={questionTimeoutMinutes}
        disabled={loading || saving || !autoContinueEnabled}
        onChange={(event) => {
          const value = Number(event.target.value);
          if (Number.isInteger(value)
            && value >= MIN_QUESTION_TIMEOUT_MINUTES && value <= MAX_QUESTION_TIMEOUT_MINUTES) {
            setQuestionTimeoutMinutes(value);
          }
        }}
      />
      <datalist id="question-timeout-presets">
        <option value="3" />
        <option value="5" />
        <option value="10" />
        <option value="15" />
        <option value="30" />
      </datalist>
      <small>完全访问模式下，确认问题无人回答时采用默认方案继续。可设置 3、5、10 分钟或其他整数，最多 30 分钟。</small>
    </label>
    <div className="settings-actions">
      <button type="button" disabled={loading || saving} onClick={() => void save()}>
        {saving ? "正在保存…" : "保存"}
      </button>
    </div>
    {status && <p role="status">{status}</p>}
  </section>;
}