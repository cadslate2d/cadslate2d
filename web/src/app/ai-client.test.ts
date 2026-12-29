import { describe, expect, test } from "vitest";
import { AiError, httpAiClient } from "./ai-client";

const service = new URL("https://ai.example.test/");

/** A client whose service answers every call with the given status and body. */
function answering(status: number, body: unknown): ReturnType<typeof httpAiClient> {
  const fetcher = (async () =>
    new Response(JSON.stringify(body), {
      status,
      headers: { "Content-Type": "application/json" },
    })) as typeof fetch;
  return httpAiClient(service, fetcher);
}

async function failureOf(client: ReturnType<typeof httpAiClient>): Promise<AiError> {
  try {
    await client.account("session");
  } catch (error) {
    if (error instanceof AiError) return error;
    throw error;
  }
  throw new Error("the call did not fail");
}

describe("a 403 from the AI service", () => {
  test("with `needs` is a plan refusal for the feature named", async () => {
    const failure = await failureOf(
      answering(403, {
        error: "This feature needs Pro.",
        needs: { plan: "pro", feature: "constraints" },
      }),
    );
    expect(failure.kind).toBe("plan");
    expect(failure.needs).toEqual({ plan: "pro", feature: "constraints" });
  });

  test("without `needs` (a suspended account) is a refusal that offers no plan", async () => {
    const failure = await failureOf(answering(403, { error: "This account may not use the AI." }));
    expect(failure.kind).toBe("refused");
    expect(failure.message).toBe("This account may not use the AI.");
    expect(failure.needs).toBeUndefined();
  });
});
