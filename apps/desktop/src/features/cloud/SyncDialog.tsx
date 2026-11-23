import { useDismiss } from "@halo/ui";
import { useRef, useState, type FormEvent } from "react";
import { cloudApi, type CloudStatus } from "./api";

type SyncDialogProps = { status: CloudStatus; onClose: () => void };

const field =
  "h-11 w-full min-w-0 rounded-control border border-white/10 bg-control px-3 text-sm text-text outline-none select-text focus:border-focus/60";
const primary =
  "h-11 rounded-control bg-focus px-4 text-[13px] font-semibold text-focus-ink disabled:opacity-50";
const quiet =
  "h-11 rounded-control px-3 text-[13px] font-medium text-text-secondary hover:bg-white/6 hover:text-text disabled:opacity-50";

/** Sign in with an emailed code, or sign out. */
export function SyncDialog({ status, onClose }: SyncDialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, onClose);
  const [step, setStep] = useState<"email" | "code">("email");
  const [email, setEmail] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await work();
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const sendCode = async (e?: FormEvent) => {
    e?.preventDefault();
    setNotice(null);
    if (await run(() => cloudApi.sendCode(email))) {
      setStep("code");
      setCode("");
      setNotice(`Code sent to ${email.trim()}.`);
    }
  };

  const verify = async (e: FormEvent) => {
    e.preventDefault();
    if (await run(() => cloudApi.verify(email, code))) onClose();
  };

  return (
    <div className="fixed inset-0 z-30 flex items-center justify-center bg-black/50 p-6">
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-label="Sync"
        className="w-[400px] rounded-popover border border-white/10 bg-surface p-5 shadow-popover"
      >
        <h2 className="text-base font-semibold">Sync</h2>

        {status.signedIn ? (
          <>
            <p className="mt-2 text-[13px] text-text-secondary">
              Signed in as <span className="font-medium text-text">{status.email}</span>.
            </p>
            <p
              role="status"
              className={`mt-3 text-[13px] ${status.error ? "text-alert" : "text-text-secondary"}`}
            >
              {status.syncing
                ? "Syncing"
                : (status.error ?? status.lastSynced ?? "Waiting for the first sync")}
            </p>
            <p className="mt-1 text-xs text-text-muted">
              Sessions, goals, plans, the trading checklist and settings sync every half minute.
              Signing out keeps everything on this Mac. It just stops syncing.
            </p>
            <p role="alert" className="mt-3 min-h-5 text-[13px] text-alert">
              {error}
            </p>
            <div className="mt-1 flex justify-end gap-2">
              <button
                type="button"
                disabled={busy || status.syncing}
                onClick={() => void cloudApi.syncNow()}
                className={quiet}
              >
                Sync now
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void run(cloudApi.signOut).then((ok) => ok && onClose())}
                className={quiet}
              >
                Sign out
              </button>
              <button type="button" onClick={onClose} className={primary}>
                Done
              </button>
            </div>
          </>
        ) : step === "email" ? (
          <form onSubmit={(e) => void sendCode(e)} noValidate>
            <p className="mt-2 text-[13px] text-text-secondary">
              Sync your sessions, goals and plan across your Macs. Halo emails you a code to sign
              in; there's no password.
            </p>
            <label className="mt-4 grid gap-1.5 text-[13px] font-medium">
              Email
              <input
                autoFocus
                type="email"
                autoComplete="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="you@example.com"
                className={field}
              />
            </label>
            <p role="alert" className="mt-3 min-h-5 text-[13px] text-alert">
              {error}
            </p>
            <div className="mt-1 flex justify-end gap-2">
              <button type="button" onClick={onClose} className={quiet}>
                Cancel
              </button>
              <button type="submit" disabled={busy || !email.trim()} className={primary}>
                {busy ? "Sending" : "Email me a code"}
              </button>
            </div>
          </form>
        ) : (
          <form onSubmit={(e) => void verify(e)} noValidate>
            <p className="mt-2 text-[13px] text-text-secondary">{notice}</p>
            <label className="mt-4 grid gap-1.5 text-[13px] font-medium">
              Code from the email
              <input
                autoFocus
                inputMode="numeric"
                autoComplete="one-time-code"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                placeholder="123456"
                maxLength={12}
                className={`${field} tracking-[0.3em] tabular-nums`}
              />
            </label>
            <p role="alert" className="mt-3 min-h-5 text-[13px] text-alert">
              {error}
            </p>
            <div className="mt-1 flex flex-wrap items-center justify-between gap-2">
              <span className="flex">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    setStep("email");
                    setError(null);
                  }}
                  className={quiet}
                >
                  Change email
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void sendCode()}
                  className={quiet}
                >
                  Send a new code
                </button>
              </span>
              <button type="submit" disabled={busy || !code.trim()} className={primary}>
                {busy ? "Signing in" : "Sign in"}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>
  );
}
