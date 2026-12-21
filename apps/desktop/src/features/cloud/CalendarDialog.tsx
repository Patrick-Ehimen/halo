import { ConfirmDialog, useDismiss } from "@halo/ui";
import { useRef, useState } from "react";
import { calendarApi, type CalendarStatus } from "./api";

type CalendarDialogProps = { status: CalendarStatus; onClose: () => void };

const primary =
  "h-11 rounded-control bg-focus px-4 text-[13px] font-semibold text-focus-ink disabled:opacity-50";
const quiet =
  "h-11 rounded-control px-3 text-[13px] font-medium text-text-secondary hover:bg-white/6 hover:text-text disabled:opacity-50";

/** Connect, refresh or disconnect Google Calendar. */
export function CalendarDialog({ status, onClose }: CalendarDialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useDismiss(ref, onClose, !confirming);

  const run = async (work: () => Promise<unknown>) => {
    setError(null);
    try {
      await work();
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return false;
    }
  };

  const line = status.connecting
    ? "Finish signing in to Google in your browser."
    : status.importing
      ? "Updating events"
      : (status.error ??
        status.lastImport ??
        (status.connected ? "Waiting for the first import" : null));

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/50 p-6">
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-label="Google Calendar"
        className="w-[420px] rounded-popover border border-white/10 bg-surface p-5 shadow-popover"
      >
        <h2 className="text-base font-semibold">Google Calendar</h2>
        <p className="mt-2 text-[13px] text-text-secondary">
          {status.connected ? (
            <>
              Connected
              {status.email && (
                <>
                  {" as "}
                  <span className="font-medium text-text">{status.email}</span>
                </>
              )}
              . The next 7 days of events from your shown calendars appear as time blocks, every 5
              minutes.
            </>
          ) : (
            "Show your meetings on the timeline. Halo reads your calendars and never changes them. Your browser opens to sign in to Google."
          )}
        </p>
        {line && (
          <p
            role="status"
            className={`mt-3 text-[13px] ${status.error ? "text-alert" : "text-text-secondary"}`}
          >
            {line}
          </p>
        )}
        <p role="alert" className="mt-3 min-h-5 text-[13px] text-alert">
          {error}
        </p>
        <div className="mt-1 flex justify-end gap-2">
          {status.connected ? (
            <>
              <button type="button" onClick={() => setConfirming(true)} className={quiet}>
                Disconnect
              </button>
              <button
                type="button"
                disabled={status.importing}
                onClick={() => void calendarApi.refresh()}
                className={quiet}
              >
                Update now
              </button>
              <button type="button" onClick={onClose} className={primary}>
                Done
              </button>
            </>
          ) : (
            <>
              <button type="button" onClick={onClose} className={quiet}>
                Cancel
              </button>
              <button
                type="button"
                disabled={status.connecting}
                onClick={() => void run(calendarApi.connect)}
                className={primary}
              >
                {status.connecting ? "Waiting for Google" : "Connect Google Calendar"}
              </button>
            </>
          )}
        </div>
      </div>
      {confirming && (
        <ConfirmDialog
          title="Disconnect Google Calendar?"
          message="Its events come off your timeline, on every Mac you sync with. Your Google Calendar itself isn't touched."
          confirmLabel="Disconnect"
          onCancel={() => setConfirming(false)}
          onConfirm={() => {
            setConfirming(false);
            void run(calendarApi.disconnect);
          }}
        />
      )}
    </div>
  );
}
