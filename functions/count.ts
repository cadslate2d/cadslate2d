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

export async function onRequestPost({
  request,
  env,
}: Context): Promise<Response> {
  if (request.headers.get("Origin") !== new URL(request.url).origin)
    return new Response(null, { status: 403 });
  if (Number(request.headers.get("Content-Length") ?? 0) > MAX_BYTES)
    return new Response(null, { status: 413 });
  const event = await request.text();
  if (!isCountedEvent(event)) return new Response(null, { status: 400 });
  env.COUNTS?.writeDataPoint({ indexes: [event], doubles: [1] });
  return new Response(null, { status: 204 });
}
