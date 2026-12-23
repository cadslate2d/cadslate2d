// What cadslate2d.com counts (ADR-0043): these names and nothing else. The
// page sends one of them, and functions/count.ts stores one of them.
export const COUNTED_EVENTS = [
  "app-visit",
  "first-draw",
  "export",
  "ai-sign-in",
  "upgrade-open",
  "flange-visit",
  "flange-download",
  "flange-open-app",
] as const;

export type CountedEvent = (typeof COUNTED_EVENTS)[number];

export const isCountedEvent = (text: string): text is CountedEvent =>
  (COUNTED_EVENTS as readonly string[]).includes(text);
