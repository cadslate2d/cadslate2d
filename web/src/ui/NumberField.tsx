// A field for a number that has its limits (#582). What is typed stays as it
// is typed: a number within the limits is applied as it goes, and any other —
// the "0" that begins "0.5", nothing at all — is only on the way to one. When
// the typing ends, on Enter or on leaving the field, a number beyond the
// limits becomes the nearest within them, and no number leaves the value as
// it was.
import { useState } from "react";

export interface Limits {
  readonly min: number;
  readonly max?: number;
  /** Whether only whole numbers are taken. */
  readonly whole?: boolean;
}

/** The number `text` says when it can be applied as it stands; otherwise nothing. */
export function applicable(text: string, limits: Limits): number | undefined {
  const value = settled(text, limits);
  return value !== undefined && value === Number(text) ? value : undefined;
}

/** The number to take when the typing ends at `text`: the nearest the limits allow, or nothing when it is no number. */
export function settled(text: string, { min, max = Infinity, whole }: Limits): number | undefined {
  const typed = Number(text);
  if (text.trim() === "" || !Number.isFinite(typed)) return undefined;
  return Math.min(max, Math.max(min, whole ? Math.round(typed) : typed));
}

export function NumberField({
  id,
  className,
  value,
  limits,
  step,
  title,
  autoFocus,
  onChange,
  onCorrected,
}: {
  id: string;
  className: string;
  value: number;
  limits: Limits;
  step?: number;
  title?: string;
  autoFocus?: boolean;
  /** A number within the limits, typed or stepped to. */
  onChange: (value: number) => void;
  /** Leaving the field put another number in place of what was typed. */
  onCorrected?: () => void;
}) {
  /** What is being typed; undefined when the field shows the value. */
  const [draft, setDraft] = useState<string>();
  /** Ends the typing; whether the value is what was typed. */
  const settle = (): boolean => {
    if (draft === undefined) return true;
    setDraft(undefined);
    const taken = settled(draft, limits);
    if (taken === undefined) return false;
    if (taken !== value) onChange(taken);
    return taken === Number(draft);
  };
  return (
    <input
      id={id}
      className={className}
      type="number"
      min={limits.min}
      max={limits.max}
      step={step}
      title={title}
      autoFocus={autoFocus}
      value={draft ?? String(value)}
      onChange={(event) => {
        const text = event.target.value;
        setDraft(text);
        const typed = applicable(text, limits);
        if (typed !== undefined && typed !== value) onChange(typed);
      }}
      onBlur={() => {
        if (!settle()) onCorrected?.();
      }}
      onKeyDown={(event) => {
        // Enter that had to put another number in place of what was typed
        // does that alone: what it would submit has not been seen.
        if (event.key === "Enter" && !settle()) event.preventDefault();
      }}
    />
  );
}
