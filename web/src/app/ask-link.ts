// A link from the tutorial's pages that puts a request in the AI's prompt,
// unsent, as the address's fragment, which stays in the browser. Anyone can
// write such a link, so it carries plain words only, for the user to read.

/** The longest request a link may put in the prompt. */
export const ASK_LIMIT = 600;

/** The fragment that puts `request` in the AI's prompt. */
export const askHash = (request: string): string => `#ask=${encodeURIComponent(request)}`;

/** The request a fragment carries: none when it has none, or one that is not to be shown. */
export function askedIn(hash: string): string | undefined {
  const [, value = ""] = /^#ask=([^&]*)$/.exec(hash) ?? [];
  let text: string;
  try {
    text = decodeURIComponent(value);
  } catch {
    return undefined;
  }
  const request = text.replace(/\p{C}+/gu, " ").trim();
  return request && request.length <= ASK_LIMIT ? request : undefined;
}
