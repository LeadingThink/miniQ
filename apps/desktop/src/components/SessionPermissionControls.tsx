import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../errorMessage";
import type { RpcClient } from "../rpc";
import type { ApprovalMode } from "../types";
import { ApprovalModeSelect } from "./ApprovalModeSelect";
import { APPROVAL_MODE_NAMES } from "./RemotePermissionNotice";
import { ConfirmDialog } from "./ui/Dialog";

const RANK: Record<ApprovalMode, number> = { alwaysAsk: 0, restrictedAuto: 1, auto: 2, fullAccess: 3 };

type Settings = { mode: ApprovalMode | null; effective: ApprovalMode };
type Props = { client: RpcClient; sessionId: string };

export function SessionPermissionControls(props: Props) {
  return <Controls key={props.sessionId} {...props} />;
}

function Controls({ client, sessionId }: Props) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [raiseTo, setRaiseTo] = useState<ApprovalMode | null>(null);
  const updating = useRef(false);
  const epoch = useRef(0);
  const load = useCallback(async () => {
    const request = ++epoch.current;
    try {
      const result = await client.call<Settings>("session.approval.get", {
        sessionId,
      });
      if (epoch.current !== request) return;
      setSettings(result);
      setError(null);
    } catch (cause) {
      if (epoch.current === request) setError(errorMessage(cause));
    }
  }, [client, sessionId]);
  useEffect(() => {
    void load();
    const stop = client.onStatus((connected) => {
      if (connected) void load();
    });
    const events = client.onEvent((event) => {
      if (
        event.type === "session_approval_changed" &&
        event.sessionId === sessionId
      )
        void load();
    });
    window.addEventListener("focus", load);
    return () => {
      epoch.current++;
      stop();
      events();
      window.removeEventListener("focus", load);
    };
  }, [client, sessionId, load]);
  const update = async (mode: ApprovalMode, confirmed = false) => {
    if (updating.current) return;
    if (
      !confirmed &&
      client.mode === "remote" &&
      settings &&
      RANK[mode] > RANK[settings.effective]
    ) {
      setRaiseTo(mode);
      return;
    }
    updating.current = true;
    setPending(true);
    const request = epoch.current;
    try {
      const result = await client.call<Settings>("session.approval.update", {
        sessionId,
        mode,
      });
      if (epoch.current === request) {
        setSettings(result);
        setError(null);
      }
    } catch (cause) {
      if (epoch.current === request) setError(errorMessage(cause));
    } finally {
      updating.current = false;
      setPending(false);
    }
  };
  return (
    <div
      className="session-permissions"
      aria-label="当前会话权限"
      aria-busy={pending}
    >
      {settings && (
        <ApprovalModeSelect
          mode={settings.effective}
          disabled={pending}
          onChange={(mode) => void update(mode)}
        />
      )}
      {!settings && !error && <span role="status">正在读取权限</span>}
      {error && (
        <span role="alert">
          {error}
          <button
            type="button"
            className="icon-button"
            title="刷新会话权限"
            aria-label="刷新会话权限"
            onClick={() => void load()}
          >
            <RefreshCw size={14} />
          </button>
        </span>
      )}
      <ConfirmDialog
        open={raiseTo !== null}
        tone="danger"
        title={raiseTo ? `将当前会话权限提升为“${APPROVAL_MODE_NAMES[raiseTo]}”？` : ""}
        description="仅影响该会话，桌面端会收到通知并可撤回。"
        confirmLabel="提升权限"
        onCancel={() => setRaiseTo(null)}
        onConfirm={() => {
          const mode = raiseTo;
          setRaiseTo(null);
          if (mode) void update(mode, true);
        }}
      />
    </div>
  );
}
