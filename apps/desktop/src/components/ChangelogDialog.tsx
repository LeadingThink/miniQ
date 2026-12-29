import { version } from "../../package.json";
import { CHANGELOG_ENTRIES } from "../changelog";
import { Button } from "./ui/Button";
import { Dialog } from "./ui/Dialog";
import "./ChangelogDialog.css";

export function ChangelogDialog({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  return (
    <Dialog
      open={open}
      title="更新日志"
      description={`当前版本 v${version}`}
      onClose={onClose}
      className="changelog-dialog"
      footer={
        <Button variant="secondary" onClick={onClose}>
          关闭
        </Button>
      }
    >
      <div className="changelog-list">
        {CHANGELOG_ENTRIES.map((entry, index) => (
          <section
            key={entry.version}
            className="changelog-release"
            aria-label={`版本 ${entry.version}`}
          >
            <header className="changelog-release-head">
              <span className={`changelog-version${index === 0 ? " latest" : ""}`}>
                v{entry.version}
              </span>
              <time className="changelog-date">{entry.date}</time>
            </header>
            <ul className="changelog-items">
              {entry.items.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
