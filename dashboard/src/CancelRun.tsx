import { useEffect, useRef, useState } from "react";
import type { Client } from "./api";
import { canCancel } from "./runwords";

type Step =
  | { readonly kind: "idle" }
  | { readonly kind: "confirming" }
  | { readonly kind: "sending" }
  | { readonly kind: "answered"; readonly ok: boolean; readonly words: string };

/**
 * A control to cancel a run that is queued or running. It asks first, in the page, and sends
 * nothing until the person says yes; then it says what the control plane answered. A run that has
 * ended has no control. What was answered stays shown after the run is read again.
 */
export function CancelRun({
  client,
  runId,
  state,
  label,
  onChanged,
}: {
  readonly client: Client;
  readonly runId: string;
  readonly state: string;
  /** What the run is called, so that a control among many says which it is for. */
  readonly label: string;
  /** Called once the control plane has answered, so that the page reads the run again. */
  readonly onChanged: () => void;
}) {
  const [step, setStep] = useState<Step>({ kind: "idle" });
  const keep = useRef<HTMLButtonElement>(null);
  const control = useRef<HTMLButtonElement>(null);
  const answer = useRef<HTMLParagraphElement>(null);
  const declined = useRef(false);
  const waiting = state === "queued";

  // Focus follows what the person did: to the safe choice when asked, back to the control when they decline, to the answer when it comes.
  useEffect(() => {
    if (step.kind === "confirming") keep.current?.focus();
    if (step.kind === "answered") answer.current?.focus();
    if (step.kind === "idle" && declined.current) {
      declined.current = false;
      control.current?.focus();
    }
  }, [step.kind]);

  async function send() {
    setStep({ kind: "sending" });
    let words: string;
    let ok = false;
    try {
      const result = await client.cancel(runId);
      if (result.ok) {
        ok = true;
        words =
          result.value.state === "cancelled"
            ? "Cancelled."
            : "Asked to stop. The run ends as cancelled when its worker says so.";
      } else {
        words = `Not cancelled: ${result.error}`;
      }
    } catch {
      words = "Not cancelled: the control plane could not be reached, and nothing was changed.";
    }
    setStep({ kind: "answered", ok, words });
    onChanged();
  }

  if (step.kind === "answered") {
    return (
      <p ref={answer} tabIndex={-1} role={step.ok ? "status" : "alert"} className="cancel-answer">
        {step.words}
      </p>
    );
  }
  if (step.kind === "confirming" || step.kind === "sending") {
    return (
      <div role="group" aria-label={`Confirm cancelling ${label}`} className="confirm">
        <p>
          {`Cancel ${label}? ${waiting ? "It has not started, so it ends at once." : "Its worker is asked to stop it, and it ends as cancelled when the worker says so."}`}
        </p>
        <div className="btns">
          <button type="button" disabled={step.kind === "sending"} onClick={() => void send()}>
            {step.kind === "sending" ? "Cancelling" : "Yes, cancel it"}
          </button>
          <button
            type="button"
            ref={keep}
            disabled={step.kind === "sending"}
            onClick={() => {
              declined.current = true;
              setStep({ kind: "idle" });
            }}
          >
            No, keep it
          </button>
        </div>
      </div>
    );
  }
  if (!canCancel(state)) return null;
  return (
    <button type="button" ref={control} aria-label={`Cancel ${label}`} onClick={() => setStep({ kind: "confirming" })}>
      Cancel
    </button>
  );
}
