import { LocalNotifications, type PendingLocalNotificationSchema } from "@capacitor/local-notifications";
import { useEffect, useMemo, useState } from "react";
import "./MobileReminders.css";

const REMINDER_MARKER = "miniq-mobile-question-reminder";
const REMINDER_TITLE = "问答提醒";
const FIRST_REMINDER_ID = 820_000_000;

type Reminder = PendingLocalNotificationSchema;

function isReminder(notification: PendingLocalNotificationSchema): notification is Reminder {
  return notification.extra?.miniqReminder === REMINDER_MARKER;
}

function formatReminderDate(value: Date): string {
  return new Intl.DateTimeFormat("zh-CN", {
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(value);
}

function nextReminderId(usedIds: number[]): number {
  const used = new Set(usedIds);
  let id = FIRST_REMINDER_ID;
  while (used.has(id)) id += 1;
  return id;
}

export function MobileReminders() {
  const [permission, setPermission] = useState<string | null>(null);
  const [question, setQuestion] = useState("");
  const [when, setWhen] = useState("");
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [pendingIds, setPendingIds] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  const refresh = async () => {
    try {
      const [permissionResult, pending] = await Promise.all([
        LocalNotifications.checkPermissions(),
        LocalNotifications.getPending(),
      ]);
      setPermission(permissionResult.display);
      setPendingIds(pending.notifications.map((notification) => notification.id));
      setReminders(pending.notifications.filter(isReminder).sort((a, b) => a.id - b.id));
      setError(null);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法读取本机提醒，请稍后重试。");
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const requestPermission = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const result = await LocalNotifications.requestPermissions();
      setPermission(result.display);
      if (result.display !== "granted") {
        setError("通知权限未开启，请在手机系统设置中允许 miniQ 发送通知。");
      } else {
        setMessage("已允许本机提醒。");
      }
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法请求通知权限，请稍后重试。");
    } finally {
      setBusy(false);
    }
  };

  const createReminder = async (event: React.FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    const text = question.trim();
    const date = new Date(when);
    if (!text || !when || Number.isNaN(date.getTime()) || date.getTime() <= Date.now()) {
      setError("请输入问题，并选择未来的提醒时间。");
      return;
    }
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      let currentPermission = permission;
      if (currentPermission === null || currentPermission === "prompt" || currentPermission === "prompt-with-rationale") {
        const result = await LocalNotifications.requestPermissions();
        currentPermission = result.display;
        setPermission(currentPermission);
      }
      if (currentPermission !== "granted") {
        throw new Error("通知权限未开启，请在手机系统设置中允许 miniQ 发送通知。");
      }
      const id = nextReminderId(pendingIds);
      const scheduledAt = date.toISOString();
      await LocalNotifications.schedule({
        notifications: [{
          id,
          title: REMINDER_TITLE,
          body: text,
          schedule: { at: date },
          extra: { miniqReminder: REMINDER_MARKER, at: scheduledAt },
        }],
      });
      setQuestion("");
      setWhen("");
      setMessage("提醒已创建。");
      await refresh();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法创建提醒，请稍后重试。");
    } finally {
      setBusy(false);
    }
  };

  const cancelReminder = async (reminder: Reminder) => {
    if (busy || !isReminder(reminder)) return;
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      await LocalNotifications.cancel({ notifications: [{ id: reminder.id }] });
      setMessage("提醒已取消。");
      await refresh();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "无法取消提醒，请稍后重试。");
    } finally {
      setBusy(false);
    }
  };

  const minimumDateTime = useMemo(() => {
    const now = new Date();
    now.setMinutes(now.getMinutes() - now.getTimezoneOffset());
    return now.toISOString().slice(0, 16);
  }, []);

  return (
    <section className="mobile-reminders" aria-labelledby="mobile-reminders-title">
      <h3 id="mobile-reminders-title">本机问答提醒</h3>
      <p className="mobile-reminders__description">在指定时间提醒你回来继续一个问题。提醒只保存在这台手机上。</p>
      {permission !== "granted" && (
        <button type="button" className="mobile-reminders__permission" disabled={busy} onClick={() => void requestPermission()}>
          {busy ? "处理中…" : "允许本机提醒"}
        </button>
      )}
      <form className="mobile-reminders__form" onSubmit={(event) => void createReminder(event)}>
        <label>
          问题
          <textarea value={question} onChange={(event) => setQuestion(event.target.value)} placeholder="例如：回来后继续比较这两个方案" rows={3} />
        </label>
        <label>
          提醒时间
          <input type="datetime-local" value={when} min={minimumDateTime} onChange={(event) => setWhen(event.target.value)} />
        </label>
        <button type="submit" disabled={busy}>创建提醒</button>
      </form>
      {error && <p className="mobile-reminders__feedback mobile-reminders__feedback--error" role="alert">{error}</p>}
      {message && <p className="mobile-reminders__feedback" role="status">{message}</p>}
      <div className="mobile-reminders__list" aria-label="已创建的问答提醒">
        <strong>已创建的提醒</strong>
        {reminders.length === 0 ? <p className="mobile-reminders__empty">暂无提醒。</p> : reminders.map((reminder) => (
          <article className="mobile-reminders__item" key={reminder.id}>
            <div><p>{reminder.body}</p><time>{reminder.extra?.at || reminder.schedule?.at
              ? formatReminderDate(new Date(reminder.extra?.at || reminder.schedule?.at as Date))
              : "时间未知"}</time></div>
            <button type="button" className="mobile-reminders__cancel" disabled={busy} onClick={() => void cancelReminder(reminder)}>取消</button>
          </article>
        ))}
      </div>
    </section>
  );
}
