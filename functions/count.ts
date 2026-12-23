// POST /count on cadslate2d.com, a Cloudflare Pages Function (ADR-0043):
// adds one to an event the site counts. It stores the event's name and the
// time, and reads nothing about who sent it. Without the COUNTS binding it
// stores nothing.
import { isCountedEvent } from "../web/src/app/counted-events";

interface Context {
  readonly request: Request;
  readonly env: {
    /** A Workers Analytics Engine dataset. */
    readonly COUNTS?: {
      writeDataPoint(point: { indexes: string[]; doubles: number[] }): void;
    };
  };
}

/** Longer than any event's name. */
const MAX_BYTES = 64;

/** The body as text, or `undefined` once it is longer than an event: it says its own length, or none, as it likes. */
async function shortBody(request: Request): Promise<string | undefined> {
  if (!request.body) return "";
  const reader = request.body.getReader();
  const decoder = new TextDecoder();
  let text = "";
  let length = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return text + decoder.decode();
    length += value.byteLength;
    if (length > MAX_BYTES) {
      await reader.cancel();
      return undefined;
    }
    text += decoder.decode(value, { stream: true });
  }
}

export async function onRequestPost({
  request,
  env,
}: Context): Promise<Response> {
  if (request.headers.get("Origin") !== new URL(request.url).origin)
    return new Response(null, { status: 403 });
  const event = await shortBody(request);
  if (event === undefined) return new Response(null, { status: 413 });
  if (!isCountedEvent(event)) return new Response(null, { status: 400 });
  env.COUNTS?.writeDataPoint({ indexes: [event], doubles: [1] });
  return new Response(null, { status: 204 });
}
