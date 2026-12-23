// Event counts (ADR-0043): a name from a fixed list, at most once per page
// load, with no identifier and nothing of the drawing. Only a build made
// with `VITE_COUNT_EVENTS=on` counts, and never for a browser that asks not
// to be tracked.
import type { CountedEvent } from "./counted-events";

export type Count = (event: CountedEvent) => void;

/** Whether this build counts: what the pages then say about it follows. */
export const COUNTS_EVENTS = import.meta.env.VITE_COUNT_EVENTS === "on";

export function counter(on: boolean, send: (event: CountedEvent) => void): Count {
  const sent = new Set<CountedEvent>();
  return (event) => {
    if (!on || sent.has(event)) return;
    sent.add(event);
    send(event);
  };
}

type Asks = Pick<Navigator, "doNotTrack"> & { readonly globalPrivacyControl?: boolean };

export const asksNotToBeTracked = (browser: Asks): boolean =>
  browser.globalPrivacyControl === true || browser.doNotTrack === "1";

export const countEvent: Count = counter(
  COUNTS_EVENTS && !asksNotToBeTracked(navigator),
  // The site's own origin (functions/count.ts). A beacon outlives the page
  // it is sent from, and nothing waits for it or hears that it failed.
  (event) => void navigator.sendBeacon("/count", event),
);
