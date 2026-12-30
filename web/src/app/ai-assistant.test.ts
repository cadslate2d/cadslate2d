import type { CountedEvent } from "./counted-events";
import { beforeAll, describe, expect, test } from "vitest";
import { CadEngine, type AiContext, type ProposalSummary } from "../cad/engine";
import { loadEngineForTests } from "../cad/test-support";
import {
  AiAssistant,
  STALE_PAGE,
  withoutSignIn,
  type AssistantHost,
  type SessionStore,
} from "./ai-assistant";
import type { MadePicture } from "./pictures";
import { AiError, type AiAnswer, type AiClient, type AiRequest, type Allowance } from "./ai-client";

const allowance = (remaining: number): Allowance => ({
  plan: "free",
  used: 100 - remaining,
  allowance: 100,
  remaining,
  resetsAt: "2026-11-01T00:00:00Z",
  promptLimit: 2000,
});

const CIRCLE = { version: 1, operations: [{ op: "circle", center: [0, 0], radius: 5 }] };

class FakeClient implements AiClient {
  links: string[] = [];
  asked: { session: string; request: AiRequest }[] = [];
  outcomes: [number, string][] = [];
  /** The option each report named. */
  options: number[] = [];
  answer: AiAnswer | AiError = {
    request: 1,
    reply: "A circle.",
    intent: CIRCLE,
    alternatives: [],
    allowance: allowance(99),
  };
  signedOut = 0;
  deleted = 0;
  valid = new Set(["good-token"]);
  async requestLink(email: string) {
    this.links.push(email);
  }
  async openSession(token: string) {
    if (!this.valid.has(token)) throw new AiError("signed-out", "That sign-in link has expired.");
    return { session: "s1", email: "me@example.com", expiresAt: "2999-01-01T00:00:00Z" };
  }
  plan = "free";
  async account(session: string) {
    if (session !== "s1") throw new AiError("signed-out", "Sign in to use the AI.");
    return {
      email: "me@example.com",
      plan: this.plan,
      allowance: { ...allowance(100), plan: this.plan },
      billing: {
        available: true,
        cancelAtPeriodEnd: false,
        paymentFailed: false,
        manageable: this.plan === "pro",
      },
    };
  }
  pages: string[] = [];
  async checkout(_session: string, interval: "month" | "year") {
    if (this.plan === "pro") throw new AiError("invalid", "This account is on Pro already.");
    this.pages.push(`checkout ${interval}`);
    return `https://checkout.stripe.test/${interval}`;
  }
  async portal() {
    if (this.plan !== "pro") throw new AiError("invalid", "There is no subscription to manage.");
    this.pages.push("portal");
    return "https://billing.stripe.test/p";
  }
  async signOut() {
    this.signedOut += 1;
  }
  async deleteAccount() {
    this.deleted += 1;
  }
  async interpret(session: string, request: AiRequest) {
    this.asked.push({ session, request });
    if (this.answer instanceof AiError) throw this.answer;
    return this.answer;
  }
  async reportOutcome(
    _session: string,
    request: number,
    outcome: "accepted" | "rejected",
    option?: number,
  ) {
    this.outcomes.push([request, outcome]);
    this.options.push(option ?? 0);
  }
  explained: [number, string][] = [];
  explanation: string | AiError = "Those lines are parallel, so they never meet.";
  async explain(_session: string, request: number, reason: string) {
    this.explained.push([request, reason]);
    if (this.explanation instanceof AiError) throw this.explanation;
    return this.explanation;
  }
}

class FakeHost implements AssistantHost {
  context: AiContext = { layers: ["0"], objects: [], parameters: [], leftOut: 0, groups: [] };
  proposed: string[] = [];
  accepted = 0;
  rejected = 0;
  aiContext() {
    return this.context;
  }
  unit() {
    return "mm";
  }
  /** The picture handed over with each document proposed (#529). */
  pictures: (MadePicture | undefined)[] = [];
  propose(intent: string, picture?: MadePicture) {
    this.proposed.push(intent);
    this.pictures.push(picture);
  }
  picks: MadePicture | Error | undefined;
  async pickPicture() {
    if (this.picks instanceof Error) throw this.picks;
    return this.picks;
  }
  acceptProposal(): string | undefined {
    this.accepted += 1;
    return undefined;
  }
  rejectProposal() {
    this.rejected += 1;
  }
  opened: string[] = [];
  counted: CountedEvent[] = [];
  count = (event: CountedEvent) => void this.counted.push(event);
  copied: string[] = [];
  refuseClipboard = false;
  async copyText(text: string) {
    if (this.refuseClipboard) throw new Error("not allowed");
    this.copied.push(text);
  }
  openPage(url: string) {
    this.opened.push(url);
  }
  stopped: string | undefined;
  proposalSummary(): ProposalSummary | undefined {
    return {
      headline: "Adds 1 object",
      added: 1,
      changed: 0,
      removed: 0,
      operations: ["CIRCLE"],
      underlay: false,
      ...(this.stopped ? { error: this.stopped } : {}),
    };
  }
}

class MemoryStore implements SessionStore {
  value: string | undefined;
  get() {
    return this.value;
  }
  set(value: string | undefined) {
    this.value = value;
  }
}

/** A host whose proposals are the real engine's, as the app's are. */
class EngineHost extends FakeHost {
  readonly engine = new CadEngine();
  override propose(intent: string, picture?: MadePicture) {
    super.propose(intent, picture);
    this.engine.propose(intent, picture);
  }
  override acceptProposal() {
    super.acceptProposal();
    return this.engine.acceptProposal().refused;
  }
  override rejectProposal() {
    super.rejectProposal();
    this.engine.rejectProposal();
  }
  override proposalSummary() {
    return this.engine.proposalSummary();
  }
  /** Types each line at the command line. */
  enter(...lines: string[]) {
    for (const line of lines) this.engine.submitText(line);
  }
  lastSaid() {
    return this.engine.logSince(0).at(-1);
  }
}

async function signedIn<Host extends FakeHost = FakeHost>(host: Host = new FakeHost() as Host) {
  const client = new FakeClient();
  const store = new MemoryStore();
  const assistant = new AiAssistant(host, client, store);
  const rest = await assistant.start("#ai-sign-in=good-token");
  return { client, host, store, assistant, rest };
}

describe("the AI assistant (#260)", () => {
  test("a build without the service has no AI, and starting does nothing", async () => {
    const assistant = new AiAssistant(new FakeHost(), undefined, new MemoryStore());
    expect(assistant.getSnapshot().status).toBe("unconfigured");
    expect(await assistant.start("#ai-sign-in=x")).toBe("#ai-sign-in=x");
    await assistant.ask("a circle");
    expect(assistant.getSnapshot().turns).toEqual([]);
  });

  // #408: an answer belongs to the account it was asked in.
  test("an answer that arrives after signing out, or as an error, is dropped", async () => {
    for (const ending of ["sign out", "delete"] as const) {
      for (const comes of ["answer", "error"] as const) {
        const { assistant, client, host } = await signedIn();
        let settle!: (answer: AiAnswer) => void;
        let fail!: (error: AiError) => void;
        client.interpret = (session, request) => {
          client.asked.push({ session, request });
          return new Promise<AiAnswer>((resolve, reject) => {
            settle = resolve;
            fail = reject;
          });
        };
        const asking = assistant.ask("a circle");
        expect(assistant.getSnapshot().busy).toBe(true);
        if (ending === "sign out") await assistant.signOut();
        else await assistant.deleteAccount();
        if (comes === "answer") {
          settle({
            request: 7,
            reply: "A circle.",
            intent: CIRCLE,
            alternatives: [],
            allowance: allowance(98),
          });
        } else {
          fail(new AiError("unavailable", "The service is not answering."));
        }
        await asking;
        const what = `${ending}, then the ${comes}`;
        expect(host.proposed, what).toHaveLength(0);
        expect(assistant.getSnapshot(), what).toMatchObject({
          status: "signed-out",
          turns: [],
          busy: false,
          error: undefined,
          proposal: undefined,
        });
      }
    }
  });

  test("the AI's explanation of a stopped proposal, coming after signing out, is dropped", async () => {
    const { assistant, client, host } = await signedIn();
    host.stopped = "operation 0: FILLET refused: The lines are parallel";
    let settle!: (text: string) => void;
    client.explain = (_session, request, reason) => {
      client.explained.push([request, reason]);
      return new Promise<string>((resolve) => {
        settle = resolve;
      });
    };
    const asking = assistant.ask("fillet these");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(client.explained).toHaveLength(1);
    await assistant.signOut();
    settle("Those lines are parallel, so they never meet.");
    await asking;
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      turns: [],
      busy: false,
    });
  });

  test("an account read back after signing out does not sign the panel in again", async () => {
    const { assistant, client } = await signedIn();
    let settle!: () => void;
    const account = client.account.bind(client);
    client.account = (session) =>
      new Promise((resolve) => {
        settle = () => resolve(account(session));
      });
    const refreshing = assistant.refresh();
    await assistant.signOut();
    settle();
    await refreshing;
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      email: undefined,
      error: undefined,
    });

    // Nor does an error then.
    const again = await signedIn();
    again.client.account = () =>
      new Promise((_resolve, reject) => {
        settle = () => reject(new AiError("unavailable", "The service is not answering."));
      });
    const failing = again.assistant.refresh();
    await again.assistant.signOut();
    settle();
    await failing;
    expect(again.assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      error: undefined,
    });
  });

  // #592: coming back to the window reads the account in the background.
  test("an account that cannot be read while a request is out leaves the panel busy", async () => {
    for (const comes of ["answer", "error"] as const) {
      const { assistant, client } = await signedIn();
      const good = client.answer as AiAnswer;
      let settle!: (answer: AiAnswer) => void;
      let fail!: (error: AiError) => void;
      client.interpret = (session, request) => {
        client.asked.push({ session, request });
        return new Promise<AiAnswer>((resolve, reject) => {
          settle = resolve;
          fail = reject;
        });
      };
      const account = client.account.bind(client);
      client.account = () => Promise.reject(new AiError("offline", "The service is not reached."));
      const asking = assistant.ask("a circle");
      await assistant.refresh();
      expect(assistant.getSnapshot()).toMatchObject({ busy: true, error: undefined });
      // A second request is not sent, which would count against the plan.
      await assistant.ask("a circle");
      expect(client.asked).toHaveLength(1);
      // Nor does an account that is read free the panel.
      client.account = account;
      await assistant.refresh();
      expect(assistant.getSnapshot().busy).toBe(true);

      if (comes === "answer") settle(good);
      else fail(new AiError("unavailable", "The AI is not available right now."));
      await asking;
      expect(assistant.getSnapshot().busy).toBe(false);
      if (comes === "answer") expect(assistant.getSnapshot().proposal).toBeDefined();
      else expect(assistant.getSnapshot().error?.kind).toBe("unavailable");
    }
  });

  test("with no request out, an account that cannot be read says why", async () => {
    const { assistant, client } = await signedIn();
    client.account = () => Promise.reject(new AiError("offline", "The service is not reached."));
    await assistant.refresh();
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-in",
      busy: false,
      error: { kind: "offline" },
    });
  });

  test("a session found over while a request is out ends it, and its answer is dropped", async () => {
    const { assistant, client, host, store } = await signedIn();
    const good = client.answer as AiAnswer;
    let settle!: (answer: AiAnswer) => void;
    client.interpret = () => new Promise<AiAnswer>((resolve) => (settle = resolve));
    client.account = () => Promise.reject(new AiError("signed-out", "Sign in to use the AI."));
    const asking = assistant.ask("a circle");
    await assistant.refresh();
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      busy: false,
      error: { kind: "signed-out" },
    });
    expect(store.value).toBeUndefined();
    settle(good);
    await asking;
    expect(host.proposed).toEqual([]);
    expect(assistant.getSnapshot().busy).toBe(false);
  });

  test("every call that makes the panel busy frees it when it fails", async () => {
    const { assistant, client } = await signedIn();
    const failure = () => Promise.reject(new AiError("unavailable", "Not right now."));
    client.checkout = failure;
    client.portal = failure;
    client.deleteAccount = failure;
    client.requestLink = failure;
    const calls = [
      () => assistant.upgrade("month"),
      () => assistant.manage(),
      () => assistant.deleteAccount(),
      () => assistant.requestLink("me@example.com"),
    ];
    for (const call of calls) {
      const calling = call();
      expect(assistant.getSnapshot().busy, String(call)).toBe(true);
      await calling;
      expect(assistant.getSnapshot(), String(call)).toMatchObject({
        busy: false,
        error: { kind: "unavailable" },
      });
    }
  });

  // #409: what is left of the fragment is a fragment, wherever the token was.
  test("the sign-in token is taken out of the fragment, and the rest kept as one", async () => {
    expect(withoutSignIn("#ai-sign-in=t&tab=ai")).toBe("#tab=ai");
    expect(withoutSignIn("#tab=ai&ai-sign-in=t")).toBe("#tab=ai");
    expect(withoutSignIn("#a=1&ai-sign-in=t&b=2")).toBe("#a=1&b=2");
    expect(withoutSignIn("#ai-sign-in=t")).toBe("");
    expect(withoutSignIn("#tab=ai")).toBe("#tab=ai");
    expect(withoutSignIn("#")).toBe("");
    expect(withoutSignIn("")).toBe("");
    const client = new FakeClient();
    const assistant = new AiAssistant(new FakeHost(), client, new MemoryStore());
    expect(await assistant.start("#ai-sign-in=good-token&tab=ai")).toBe("#tab=ai");
    expect(assistant.getSnapshot().status).toBe("signed-in");
  });

  test("a request or a reply is copied to the clipboard; a refusal copies nothing and breaks nothing", async () => {
    const { assistant, host } = await signedIn();
    expect(await assistant.copy("A circle.")).toBe(true);
    expect(host.copied).toEqual(["A circle."]);
    host.refuseClipboard = true;
    expect(await assistant.copy("again")).toBe(false);
    expect(host.copied).toEqual(["A circle."]);
    expect(assistant.getSnapshot().error).toBeUndefined();
  });

  // #363: how an answer was checked comes with its proposal.
  test("an answer's trail is its proposal's", async () => {
    const { assistant, client } = await signedIn();
    const trail = {
      stated: ["A2", "1:50"],
      rounds: [['The request requires "a WALL layer", and the drawing does not do it.']],
      checked: [{ says: "a WALL layer", met: true }],
      departs: [],
    };
    client.answer = {
      request: 7,
      reply: "The walls.",
      intent: CIRCLE,
      alternatives: [],
      trail,
      allowance: allowance(98),
    };
    await assistant.ask("walls on a WALL layer");
    expect(assistant.getSnapshot().proposal?.trail).toEqual(trail);
  });

  test("a suggested request waits for the prompt, is taken once, and is never sent", async () => {
    const { assistant, client } = await signedIn();
    const asked = client.asked.length;
    assistant.suggest("A round flange centred at 0,0");
    expect(assistant.getSnapshot().suggested).toBe("A round flange centred at 0,0");
    expect(assistant.takeSuggestion()).toBe("A round flange centred at 0,0");
    expect(assistant.getSnapshot().suggested).toBeUndefined();
    expect(assistant.takeSuggestion()).toBeUndefined();
    expect(client.asked.length).toBe(asked);
    expect(assistant.getSnapshot().turns).toEqual([]);
  });

  test("signs in from the link's token, keeps the session, and takes the token off the address", async () => {
    const { assistant, store, rest } = await signedIn();
    expect(rest).toBe("");
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-in",
      email: "me@example.com",
      allowance: { remaining: 100 },
    });
    expect(JSON.parse(store.value ?? "{}")).toMatchObject({ session: "s1" });

    // The next visit finds the kept session.
    const again = new AiAssistant(new FakeHost(), new FakeClient(), store);
    expect(await again.start("#other")).toBe("#other");
    expect(again.getSnapshot().status).toBe("signed-in");
  });

  test("a spent link says so; an expired kept session is forgotten", async () => {
    const assistant = new AiAssistant(new FakeHost(), new FakeClient(), new MemoryStore());
    await assistant.start("#ai-sign-in=spent");
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      error: { kind: "signed-out", message: "That sign-in link has expired." },
    });
    const store = new MemoryStore();
    store.value = JSON.stringify({ session: "old", email: "x", expiresAt: "2000-01-01T00:00:00Z" });
    const expired = new AiAssistant(new FakeHost(), new FakeClient(), store);
    await expired.start("");
    expect(expired.getSnapshot().status).toBe("signed-out");
    expect(store.value).toBeUndefined();
  });

  // #590: only the service's word that a session is over signs anyone out.
  test("a service that does not answer at the start signs no one out", async () => {
    const failures = [
      new AiError("offline", "The AI service cannot be reached. Check the connection."),
      new AiError("unavailable", "The AI service is not available right now."),
      new SyntaxError("a gateway's page, not JSON"),
    ];
    for (const failure of failures) {
      const { store } = await signedIn();
      const kept = store.value;
      const client = new FakeClient();
      const account = client.account.bind(client);
      client.account = () => Promise.reject(failure);
      const assistant = new AiAssistant(new FakeHost(), client, store);
      await assistant.start("");
      expect(assistant.getSnapshot()).toMatchObject({
        status: "unreached",
        email: "me@example.com",
        error: { kind: failure instanceof AiError ? failure.kind : "unavailable" },
      });
      expect(store.value).toBe(kept);
      // Back at the window with the service still away: the same.
      await assistant.refresh();
      expect(assistant.getSnapshot()).toMatchObject({ status: "unreached", busy: false });
      // And once it answers, the session goes on, with nothing left of the problem.
      client.account = account;
      await assistant.refresh();
      expect(assistant.getSnapshot()).toMatchObject({
        status: "signed-in",
        email: "me@example.com",
        allowance: { remaining: 100 },
        error: undefined,
      });
      await assistant.ask("a circle");
      expect(assistant.getSnapshot().proposal).toBeDefined();
    }
  });

  test("a link spent just before the service went away is not asked for again", async () => {
    const client = new FakeClient();
    const account = client.account.bind(client);
    client.account = () => Promise.reject(new AiError("offline", "Not reached."));
    const store = new MemoryStore();
    const assistant = new AiAssistant(new FakeHost(), client, store);
    expect(await assistant.start("#ai-sign-in=good-token")).toBe("");
    expect(assistant.getSnapshot()).toMatchObject({ status: "unreached", busy: false });
    client.account = account;
    await assistant.refresh();
    expect(assistant.getSnapshot().status).toBe("signed-in");
  });

  test("a kept session the service refuses is over, at the start or after", async () => {
    const over = () => Promise.reject(new AiError("signed-out", "Sign in to use the AI."));
    const first = await signedIn();
    const client = new FakeClient();
    client.account = over;
    const refused = new AiAssistant(new FakeHost(), client, first.store);
    await refused.start("");
    expect(refused.getSnapshot()).toMatchObject({ status: "signed-out" });
    expect(first.store.value).toBeUndefined();

    const second = await signedIn();
    const later = new FakeClient();
    later.account = () => Promise.reject(new AiError("offline", "Not reached."));
    const assistant = new AiAssistant(new FakeHost(), later, second.store);
    await assistant.start("");
    later.account = over;
    await assistant.refresh();
    expect(assistant.getSnapshot().status).toBe("signed-out");
    expect(second.store.value).toBeUndefined();
  });

  test("while the service does not answer, one can sign out, and a link leaves a kept session", async () => {
    const { store } = await signedIn();
    const kept = store.value;
    const client = new FakeClient();
    client.account = () => Promise.reject(new AiError("offline", "Not reached."));
    const away = new FakeClient();
    away.openSession = () => Promise.reject(new AiError("offline", "Not reached."));
    const linked = new AiAssistant(new FakeHost(), away, store);
    await linked.start("#ai-sign-in=good-token");
    expect(linked.getSnapshot()).toMatchObject({
      status: "signed-out",
      error: { kind: "offline" },
    });
    expect(store.value).toBe(kept);

    const assistant = new AiAssistant(new FakeHost(), client, store);
    await assistant.start("");
    await assistant.signOut();
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      email: undefined,
      error: undefined,
    });
    expect(store.value).toBeUndefined();
  });

  // A refusal of the link is about its token, not about the session kept.
  describe("a link the service refuses", () => {
    const LINK = "That sign-in link has expired.";
    const start = async (client: FakeClient, store: SessionStore) => {
      const assistant = new AiAssistant(new FakeHost(), client, store);
      expect(await assistant.start("#ai-sign-in=spent&tab=ai")).toBe("#tab=ai");
      return assistant;
    };

    test("leaves a good kept session signed in, and says so", async () => {
      const { store } = await signedIn();
      const kept = store.value;
      const assistant = await start(new FakeClient(), store);
      const error = {
        kind: "invalid",
        message: `${LINK} You are still signed in as me@example.com.`,
      };
      expect(assistant.getSnapshot()).toMatchObject({
        status: "signed-in",
        email: "me@example.com",
        allowance: { remaining: 100 },
        busy: false,
        error,
      });
      expect(store.value).toBe(kept);
      // Coming back to the window does not take the news away; asking does.
      await assistant.refresh();
      expect(assistant.getSnapshot()).toMatchObject({ status: "signed-in", error });
      await assistant.ask("a circle");
      expect(assistant.getSnapshot().proposal).toBeDefined();
      expect(assistant.getSnapshot().error).toBeUndefined();
    });

    test("with a kept session refused too, or expired, signs out with the link's error", async () => {
      const sessions = [
        { session: "over", email: "me@example.com", expiresAt: "2999-01-01T00:00:00Z" },
        { session: "s1", email: "me@example.com", expiresAt: "2000-01-01T00:00:00Z" },
      ];
      for (const session of sessions) {
        const store = new MemoryStore();
        store.value = JSON.stringify(session);
        const client = new FakeClient();
        const checked: string[] = [];
        const account = client.account.bind(client);
        client.account = (asked) => {
          checked.push(asked);
          return account(asked);
        };
        const assistant = await start(client, store);
        expect(checked).toEqual(session.session === "over" ? ["over"] : []);
        expect(assistant.getSnapshot()).toMatchObject({
          status: "signed-out",
          email: undefined,
          busy: false,
          error: { kind: "signed-out", message: LINK },
        });
        expect(store.value).toBeUndefined();
      }
    });

    test("with no kept session, signs out with the link's error", async () => {
      const store = new MemoryStore();
      const assistant = await start(new FakeClient(), store);
      expect(assistant.getSnapshot()).toMatchObject({
        status: "signed-out",
        busy: false,
        error: { kind: "signed-out", message: LINK },
      });
      expect(store.value).toBeUndefined();
    });

    test("with the service away before the kept session is checked, keeps it to ask again", async () => {
      const { store } = await signedIn();
      const kept = store.value;
      const client = new FakeClient();
      const account = client.account.bind(client);
      client.account = () => Promise.reject(new AiError("offline", "Not reached."));
      const assistant = await start(client, store);
      expect(assistant.getSnapshot()).toMatchObject({
        status: "unreached",
        email: "me@example.com",
        busy: false,
        error: { kind: "offline", message: `${LINK} Not reached.` },
      });
      expect(store.value).toBe(kept);
      client.account = account;
      await assistant.refresh();
      expect(assistant.getSnapshot()).toMatchObject({ status: "signed-in", error: undefined });
    });
  });

  test("asks for a link and waits for the email", async () => {
    const client = new FakeClient();
    const assistant = new AiAssistant(new FakeHost(), client, new MemoryStore());
    await assistant.start("");
    await assistant.requestLink(" me@example.com ");
    expect(client.links).toEqual(["me@example.com"]);
    expect(assistant.getSnapshot()).toMatchObject({ status: "link-sent", email: "me@example.com" });
  });

  test("without a selection a request goes alone and its document is proposed", async () => {
    const { assistant, client, host } = await signedIn();
    await assistant.ask("a circle");
    expect(client.asked).toEqual([{ session: "s1", request: { prompt: "a circle", unit: "mm" } }]);
    expect(host.proposed).toEqual([JSON.stringify(CIRCLE)]);
    expect(assistant.getSnapshot()).toMatchObject({
      turns: [
        { role: "you", text: "a circle" },
        { role: "ai", text: "A circle." },
      ],
      proposal: { headline: "Adds 1 object", request: 1 },
      allowance: { remaining: 99 },
    });
  });

  test("with a selection the user sees what would go and decides; nothing goes before", async () => {
    const { assistant, client, host } = await signedIn();
    host.context = {
      layers: ["0", "HOLES"],
      objects: [{ id: 4, kind: "circle", geometry: "center 30, 30; radius 8", layer: "HOLES" }],
      parameters: [],
      leftOut: 0,
      groups: [],
    };
    await assistant.ask("move these up 25");
    expect(client.asked).toEqual([]);
    expect(assistant.getSnapshot().consent?.context.objects).toHaveLength(1);

    await assistant.sendWithout();
    expect(client.asked[0]?.request.context).toBeUndefined();

    await assistant.ask("move these up 25");
    await assistant.sendWithContext();
    expect(client.asked[1]?.request.context).toEqual({
      layers: ["0", "HOLES"],
      objects: [{ id: 4, kind: "circle", geometry: "center 30, 30; radius 8", layer: "HOLES" }],
    });

    await assistant.ask("and again");
    assistant.cancelConsent();
    expect(client.asked).toHaveLength(2);
    expect(assistant.getSnapshot().consent).toBeUndefined();
  });

  test("a part's parameters go with its objects, shown before they are sent (#274)", async () => {
    const { assistant, client, host } = await signedIn();
    host.context = {
      layers: ["0"],
      objects: [{ id: 1, kind: "line", geometry: "start 0, 0; end 120, 0", layer: "0" }],
      parameters: ["d1 = 120: horizontal distance, id 1 start to id 1 end"],
      leftOut: 0,
      groups: [],
    };
    await assistant.ask("make it 20 wider");
    expect(assistant.getSnapshot().consent?.context.parameters).toEqual([
      "d1 = 120: horizontal distance, id 1 start to id 1 end",
    ]);
    await assistant.sendWithContext();
    expect(client.asked[0]?.request.context?.parameters).toEqual([
      "d1 = 120: horizontal distance, id 1 start to id 1 end",
    ]);
  });

  test("accept, reject, and revise act on the proposal and report what the user did", async () => {
    const { assistant, client, host } = await signedIn();
    await assistant.ask("a circle");
    assistant.accept();
    expect(host.accepted).toBe(1);
    expect(assistant.getSnapshot().proposal).toBeUndefined();

    await assistant.ask("a circle");
    assistant.reject();
    expect(host.rejected).toBe(1);

    client.answer = {
      request: 3,
      reply: "A circle.",
      intent: CIRCLE,
      alternatives: [],
      allowance: allowance(97),
    };
    await assistant.ask("a circle");
    assistant.revise();
    expect(assistant.getSnapshot().revising).toBe("a circle");
    client.answer = {
      request: 4,
      reply: "A bigger one.",
      intent: CIRCLE,
      alternatives: [],
      allowance: allowance(96),
    };
    await assistant.ask("make it bigger");
    // The revision goes with the proposal it refines.
    expect(client.asked.at(-1)?.request).toMatchObject({
      prompt: "make it bigger",
      unit: "mm",
      previous: { prompt: "a circle", intent: CIRCLE },
    });
    // The revised proposal replaced the first, which was not taken.
    expect(host.rejected).toBe(2);
    expect(assistant.getSnapshot().proposal?.request).toBe(4);
    // Each proposal is shown where its answer came: the revision asked
    // after the first, the first's place saying it was replaced, the
    // revised one after its own answer, to accept, revise, or reject.
    const { turns, proposal } = assistant.getSnapshot();
    const at = turns.findIndex((turn) => turn.text === "make it bigger");
    expect(turns.slice(at - 3, at + 1).map((turn) => [turn.role, turn.text])).toEqual([
      ["you", "a circle"],
      ["ai", "A circle."],
      ["notice", "Adds 1 object: replaced by the answer below."],
      ["you", "make it bigger"],
    ]);
    expect(turns[at + 1]).toEqual({ role: "ai", text: "A bigger one." });
    expect(proposal?.at).toBe(at + 2);
    expect(turns).toHaveLength(at + 2);
    // What the service measured the revision to change is the proposal's.
    expect(proposal?.revised).toBeUndefined();
    assistant.revise();
    client.answer = {
      request: 5,
      reply: "The stair, again.",
      intent: CIRCLE,
      alternatives: [],
      revised: ["B-B · STAIR: 10 replaced"],
      allowance: allowance(95),
    };
    await assistant.ask("the stair only");
    expect(assistant.getSnapshot().proposal?.revised).toEqual(["B-B · STAIR: 10 replaced"]);
    await Promise.resolve();
    expect(client.outcomes).toEqual([
      [1, "accepted"],
      [1, "rejected"],
      [3, "rejected"],
      [4, "rejected"],
    ]);
    // Once taken or dropped, the next request revises nothing.
    assistant.accept();
    await assistant.ask("a circle");
    expect(client.asked.at(-1)?.request.previous).toBeUndefined();
  });

  test("each request carries the conversation before it, and what of it was drawn", async () => {
    const { assistant, client } = await signedIn();
    const RECTANGLE = {
      version: 1,
      operations: [{ op: "rectangle", corner: [0, 0], other: [1000, 3000] }],
    };
    client.answer = {
      request: 1,
      reply: "A rectangle.",
      intent: RECTANGLE,
      alternatives: [],
      allowance: allowance(99),
    };
    await assistant.ask("draw a rectangle, 10m x 30m, in centimeters");
    // The first request has no conversation before it.
    expect(client.asked[0]?.request.history).toBeUndefined();
    assistant.accept();

    client.answer = {
      request: 2,
      reply: "A circle.",
      intent: CIRCLE,
      alternatives: [],
      allowance: allowance(98),
    };
    await assistant.ask("a circle at the center of the rectangle, radius 100 cm");
    expect(client.asked[1]?.request.history).toEqual([
      {
        prompt: "draw a rectangle, 10m x 30m, in centimeters",
        reply: "A rectangle.",
        intent: RECTANGLE,
        accepted: true,
      },
    ]);
    assistant.reject();

    client.answer = {
      request: 3,
      reply: "Which one?",
      intent: null,
      alternatives: [],
      allowance: allowance(97),
    };
    await assistant.ask("the rectangle you've just drawn");
    expect(client.asked[2]?.request.history?.map((turn) => turn.accepted)).toEqual([true, false]);
    expect(client.asked[2]?.request.history?.[1]?.intent).toEqual(CIRCLE);

    // Only the last ten go, oldest dropped first.
    for (let n = 0; n < 12; n += 1) await assistant.ask(`request ${n}`);
    const sent = client.asked.at(-1)?.request.history ?? [];
    expect(sent).toHaveLength(10);
    expect(sent.at(-1)?.prompt).toBe("request 10");
    expect(sent[0]?.prompt).toBe("request 1");

    // Signing out forgets it.
    await assistant.signOut();
    await assistant.start("#ai-sign-in=good-token");
    await assistant.ask("a circle");
    expect(client.asked.at(-1)?.request.history).toBeUndefined();
  });

  test("an answer in a newer intent version than the page reads asks for a reload, not the AI (#347)", async () => {
    const { assistant, client, host } = await signedIn();
    host.stopped = "The proposal is not valid: version 14 is not read; this is version 13.";
    await assistant.ask("a circle");
    expect(host.rejected).toBe(1);
    expect(client.explained).toEqual([]);
    expect(assistant.getSnapshot().proposal).toBeUndefined();
    expect(assistant.getSnapshot().busy).toBe(false);
    expect(assistant.getSnapshot().turns.at(-1)).toEqual({ role: "notice", text: STALE_PAGE });
    // An older document the page does not read is the engine's ordinary refusal.
    host.stopped = "The proposal is not valid: version 0 is not read; this is version 13.";
    await assistant.ask("a circle");
    expect(client.explained).toHaveLength(1);
  });

  test("a proposal the engine stops is dropped, and the AI says why (#261)", async () => {
    const { assistant, client, host } = await signedIn();
    host.stopped = "operation 0: FILLET refused: The lines are parallel";
    client.answer = {
      request: 7,
      reply: "A fillet.",
      intent: CIRCLE,
      alternatives: [],
      allowance: allowance(99),
    };
    await assistant.ask("fillet these");
    expect(host.rejected).toBe(1);
    expect(client.explained).toEqual([[7, "operation 0: FILLET refused: The lines are parallel"]]);
    expect(assistant.getSnapshot()).toMatchObject({ busy: false, proposal: undefined });
    expect(assistant.getSnapshot().turns.slice(-2)).toEqual([
      { role: "ai", text: "A fillet." },
      { role: "ai", text: "Those lines are parallel, so they never meet." },
    ]);
    // Not a decision of the user's: nothing is reported.
    expect(client.outcomes).toEqual([]);

    // Without the AI, the engine's own words.
    client.explanation = new AiError("unavailable", "The AI is not available right now.");
    await assistant.ask("fillet these");
    expect(assistant.getSnapshot().turns.at(-1)).toEqual({
      role: "ai",
      text: "That could not be done: operation 0: FILLET refused: The lines are parallel.",
    });
  });

  test("a reply without a document proposes nothing", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = {
      request: 9,
      reply: "That is 3D: not possible.",
      intent: null,
      alternatives: [],
      allowance: allowance(99),
    };
    await assistant.ask("extrude it");
    expect(host.proposed).toEqual([]);
    expect(assistant.getSnapshot().proposal).toBeUndefined();
    expect(assistant.getSnapshot().turns.at(-1)).toEqual({
      role: "ai",
      text: "That is 3D: not possible.",
    });
  });

  test("at the limit, offline, or signed out, it says why", async () => {
    const { assistant, client, store } = await signedIn();
    client.answer = new AiError(
      "limit",
      "You have used this month's 100 AI actions.",
      allowance(0),
    );
    await assistant.ask("a circle");
    expect(assistant.getSnapshot()).toMatchObject({
      error: { kind: "limit" },
      allowance: { remaining: 0 },
      status: "signed-in",
    });
    client.answer = new AiError("offline", "The AI service cannot be reached.");
    await assistant.ask("a circle");
    expect(assistant.getSnapshot().error?.kind).toBe("offline");
    client.answer = new AiError("signed-out", "Sign in to use the AI.");
    await assistant.ask("a circle");
    expect(assistant.getSnapshot().status).toBe("signed-out");
    expect(store.value).toBeUndefined();
  });

  test("signs out and deletes the account, dropping a waiting proposal", async () => {
    const { assistant, client, host, store } = await signedIn();
    await assistant.ask("a circle");
    await assistant.signOut();
    expect(client.signedOut).toBe(1);
    expect(host.rejected).toBe(1);
    expect(store.value).toBeUndefined();
    expect(assistant.getSnapshot()).toMatchObject({ status: "signed-out", turns: [] });

    const second = await signedIn();
    await second.assistant.deleteAccount();
    expect(second.client.deleted).toBe(1);
    expect(second.assistant.getSnapshot().status).toBe("signed-out");
  });
});

describe("plans (#9, ADR-0002)", () => {
  const needsPro = (feature: string) =>
    new AiError("plan", "Floor plans through the AI are part of Pro.", undefined, {
      plan: "pro",
      feature,
    });

  test("a feature the plan does not hold is refused with the plan it needs", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = needsPro("floor_plans");
    await assistant.ask("a two-bedroom house on a 12 × 20 m plot");
    expect(assistant.getSnapshot().error).toEqual({
      kind: "plan",
      message: "Floor plans through the AI are part of Pro.",
      needs: { plan: "pro", feature: "floor_plans" },
    });
    expect(host.proposed).toEqual([]);
    expect(assistant.getSnapshot().busy).toBe(false);
  });

  test("upgrade opens Checkout beside the app; coming back on Pro clears the refusal", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = needsPro("floor_plans");
    await assistant.ask("a two-bedroom house");
    await assistant.upgrade("year");
    expect(host.opened).toEqual(["https://checkout.stripe.test/year"]);
    // The link's sign-in, and Checkout opened (ADR-0043).
    expect(host.counted).toEqual(["ai-sign-in", "upgrade-open"]);
    // Back before paying: still Free, the refusal stays.
    await assistant.refresh();
    expect(assistant.getSnapshot().error?.kind).toBe("plan");
    // Paid: Pro, and the refusal goes.
    client.plan = "pro";
    await assistant.refresh();
    expect(assistant.getSnapshot()).toMatchObject({
      allowance: { plan: "pro" },
      billing: { manageable: true },
    });
    expect(assistant.getSnapshot().error).toBeUndefined();
    await assistant.manage();
    expect(host.opened.at(-1)).toBe("https://billing.stripe.test/p");
  });

  test("a refresh keeps a problem that is not the plan's, and a failed checkout says why", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = new AiError("unavailable", "The AI is not available right now.");
    await assistant.ask("a circle");
    await assistant.refresh();
    expect(assistant.getSnapshot().error?.kind).toBe("unavailable");
    await assistant.manage();
    expect(host.opened).toEqual([]);
    expect(assistant.getSnapshot().error).toMatchObject({
      kind: "invalid",
      message: "There is no subscription to manage.",
    });
  });

  test("a suspended account's refusal stays through a refresh, even on Pro", async () => {
    const { assistant, client } = await signedIn();
    client.plan = "pro";
    client.answer = new AiError("refused", "This account may not use the AI.");
    await assistant.ask("a circle");
    expect(assistant.getSnapshot().error?.kind).toBe("refused");
    await assistant.refresh();
    expect(assistant.getSnapshot().error).toMatchObject({
      kind: "refused",
      message: "This account may not use the AI.",
    });
  });
});

// #589, over the real engine: what the panel says is what the engine did.
describe("a proposal the drawing has moved on from", () => {
  beforeAll(loadEngineForTests);

  const waiting = async () => {
    const all = await signedIn(new EngineHost());
    all.host.enter("LAYOUT", "N", "Sheet", "MODEL");
    await all.assistant.ask("a circle");
    expect(all.assistant.getSnapshot().proposal?.headline).toBe("Adds 1 object");
    return all;
  };

  test("is not said to be accepted, to the user, the service, or the AI", async () => {
    const { assistant, client, host } = await waiting();
    host.enter("L", "0,0", "10,0", "");
    assistant.accept();
    expect(assistant.getSnapshot()).toMatchObject({ proposal: undefined, revising: undefined });
    expect(assistant.getSnapshot().turns.at(-1)).toEqual({
      role: "notice",
      text: "The drawing or the space has changed since the proposal: ask again.",
    });
    expect(host.lastSaid()).toBe(assistant.getSnapshot().turns.at(-1)?.text);
    expect(client.outcomes).toEqual([]);
    await assistant.ask("move it up");
    expect(client.asked.at(-1)?.request.history?.at(-1)).toMatchObject({ accepted: false });

    // The one asked for next is applied, and said to be.
    assistant.accept();
    expect(host.lastSaid()).toBe("Proposal accepted.");
    expect(assistant.getSnapshot().turns.at(-1)?.text).toBe("Accepted: U undoes it.");
    expect(client.outcomes.at(-1)).toEqual([1, "accepted"]);
    host.engine.dispose();
  });

  test("is taken off the panel, which says so where it was shown", async () => {
    const changes: ((host: EngineHost) => void)[] = [
      (host) => host.enter("L", "0,0", "10,0", ""),
      (host) => host.enter("LAYER", "N", "WALLS", ""),
      (host) => host.enter("LAYOUT", "S", "Sheet"),
      (host) => void host.engine.newDrawing(),
    ];
    for (const change of changes) {
      const { assistant, client, host } = await waiting();
      assistant.revise();
      assistant.follow();
      expect(assistant.getSnapshot().proposal).toBeDefined();
      change(host);
      assistant.follow();
      expect(assistant.getSnapshot(), String(change)).toMatchObject({
        proposal: undefined,
        revising: undefined,
      });
      const { turns } = assistant.getSnapshot();
      expect(turns.at(-1)?.text).toMatch(/^Adds 1 object: no longer offered, /);
      expect(client.outcomes).toEqual([]);
      // Said once, and Accept has nothing left to do.
      assistant.follow();
      assistant.accept();
      expect(assistant.getSnapshot().turns).toEqual(turns);
      expect(host.accepted).toBe(0);
      host.engine.dispose();
    }
  });

  test("stays while only the view and the selection change", async () => {
    const host = new EngineHost();
    const { assistant } = await signedIn(host);
    host.engine.resize(800, 600);
    host.enter("L", "0,0", "10,0", "");
    await assistant.ask("a circle");
    // The overlay's grid follows the view: another view, another grid.
    const grid = () => host.engine.readOverlay((frame) => Array.from(frame.segments));
    const before = grid();
    host.enter("ZOOM", "E");
    expect(grid()).not.toEqual(before);
    expect(host.engine.uiState().selectionCount).toBe(0);
    host.enter("ALL");
    expect(host.engine.uiState().selectionCount).toBe(1);
    assistant.follow();
    expect(assistant.getSnapshot().proposal).toBeDefined();
    host.engine.dispose();
  });
});

// #588: what the engine itself says of a document it cannot read, which a
// fake host can only guess at.
describe("a document the engine cannot read", () => {
  beforeAll(loadEngineForTests);

  const newer = { ...CIRCLE, version: 9999 };
  const answer = (intent: unknown, alternatives: unknown[] = []): AiAnswer => ({
    request: 3,
    reply: "A circle.",
    intent,
    alternatives,
    allowance: allowance(98),
  });

  test("of a newer version, alone or with options, asks for a reload", async () => {
    for (const alternatives of [[], [newer, newer]]) {
      const { assistant, client, host } = await signedIn(new EngineHost());
      // One waiting before it is replaced as by any answer.
      await assistant.ask("a circle");
      expect(assistant.getSnapshot().proposal?.headline).toBe("Adds 1 object");
      client.answer = answer(newer, alternatives);
      await assistant.ask("another");
      expect(assistant.getSnapshot()).toMatchObject({ busy: false, proposal: undefined });
      expect(assistant.getSnapshot().allowance?.remaining).toBe(98);
      expect(assistant.getSnapshot().turns.slice(-2)).toEqual([
        { role: "ai", text: "A circle." },
        { role: "notice", text: STALE_PAGE },
      ]);
      expect(host.engine.proposalSummary()).toBeUndefined();
      expect(client.explained).toEqual([]);
      expect(client.outcomes.at(-1)).toEqual([3, "rejected"]);
      host.engine.dispose();
    }
  });

  test("of a version it reads is explained as any other stop", async () => {
    const { assistant, client, host } = await signedIn(new EngineHost());
    client.answer = answer({ version: 1, operations: [{ op: "circle", center: [0, 0] }] });
    await assistant.ask("a circle");
    expect(client.explained).toHaveLength(1);
    expect(client.explained[0]?.[1]).toMatch(/^the proposal is not valid: .*radius/);
    expect(assistant.getSnapshot()).toMatchObject({ busy: false, proposal: undefined });
    expect(assistant.getSnapshot().turns.at(-1)?.text).toBe(client.explanation);
    expect(host.engine.proposalSummary()).toBeUndefined();
    host.engine.dispose();
  });

  test("among options, says why where it is shown, and cannot be accepted", async () => {
    const { assistant, client, host } = await signedIn(new EngineHost());
    client.answer = answer(CIRCLE, [{ version: 1, operations: [{ op: "circle" }] }]);
    await assistant.ask("two options");
    assistant.showOption(1);
    expect(assistant.getSnapshot().proposal?.error).toMatch(/^the proposal is not valid: /);
    assistant.accept();
    expect(host.accepted).toBe(0);
    host.engine.dispose();
  });
});

// #591: a session the service ends takes its proposal along, as signing out does.
describe("a session that is over", () => {
  beforeAll(loadEngineForTests);

  const over = new AiError("signed-out", "Sign in to use the AI.");
  const ways: [string, (assistant: AiAssistant, client: FakeClient) => Promise<void>][] = [
    [
      "the next request",
      async (assistant, client) => {
        client.answer = over;
        await assistant.ask("another");
      },
    ],
    [
      "a revision",
      async (assistant, client) => {
        client.answer = over;
        assistant.revise();
        await assistant.ask("bigger");
      },
    ],
    [
      "the refresh on coming back to the window",
      async (assistant, client) => {
        client.account = () => Promise.reject(over);
        await assistant.refresh();
      },
    ],
    [
      "the way to Pro",
      async (assistant, client) => {
        client.checkout = () => Promise.reject(over);
        await assistant.upgrade("month");
      },
    ],
  ];

  test.each(ways)("by %s leaves nothing of it on the canvas", async (_way, end) => {
    const { assistant, client, host, store } = await signedIn(new EngineHost());
    await assistant.ask("a circle");
    expect(host.engine.proposalSummary()?.headline).toBe("Adds 1 object");
    await end(assistant, client);
    expect(host.engine.proposalSummary()).toBeUndefined();
    expect(store.value).toBeUndefined();
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      email: undefined,
      allowance: undefined,
      proposal: undefined,
      revising: undefined,
      turns: [],
      busy: false,
      error: { kind: "signed-out", message: "Sign in to use the AI." },
    });

    // Signed in again, the conversation starts afresh.
    client.answer = new FakeClient().answer;
    client.account = new FakeClient().account;
    await assistant.start("#ai-sign-in=good-token");
    await assistant.ask("a circle");
    expect(client.asked.at(-1)?.request).not.toHaveProperty("history");
    expect(client.asked.at(-1)?.request).not.toHaveProperty("previous");
    expect(assistant.getSnapshot().proposal?.headline).toBe("Adds 1 object");
    host.engine.dispose();
  });

  test("by a request with a picture drops the picture too", async () => {
    const { assistant, client, host } = await signedIn();
    host.picks = {
      name: "plan.png",
      mediaType: "image/png",
      width: 8,
      height: 4,
      bytes: new Uint8Array([1, 2, 3]),
    };
    await assistant.attach();
    expect(assistant.getSnapshot().attachment?.name).toBe("plan.png");
    client.answer = over;
    await assistant.ask("trace it");
    await assistant.sendWithout();
    expect(assistant.getSnapshot()).toMatchObject({
      status: "signed-out",
      attachment: undefined,
      consent: undefined,
    });
  });

  test("is not how any other failure ends: the proposal stays", async () => {
    const { assistant, client, host } = await signedIn();
    await assistant.ask("a circle");
    client.answer = new AiError("offline", "The AI service cannot be reached.");
    await assistant.ask("another");
    expect(assistant.getSnapshot().proposal).toBeDefined();
    expect(host.rejected).toBe(0);
  });
});

describe("options (#10)", () => {
  const circle = (radius: number) => ({
    version: 1,
    operations: [{ op: "circle", center: [0, 0], radius }],
  });
  const radiusOf = (intent: string) =>
    (JSON.parse(intent) as { operations: { radius: number }[] }).operations[0]?.radius;

  test("options are shown in turn, and the one accepted is reported", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = {
      request: 9,
      reply: "Three circles.",
      intent: circle(10),
      alternatives: [circle(20), circle(30)],
      allowance: allowance(99),
    };
    await assistant.ask("three options for a circle");
    expect(assistant.getSnapshot().proposal).toMatchObject({ request: 9, option: 0, options: 3 });
    expect(host.proposed.map(radiusOf)).toEqual([10]);

    assistant.showOption(1);
    expect(assistant.getSnapshot().proposal).toMatchObject({ option: 1 });
    // One option on the canvas at a time: the one before is taken off.
    expect(host.rejected).toBe(1);
    expect(host.proposed.map(radiusOf)).toEqual([10, 20]);
    assistant.showOption(-2); // round, to the last
    expect(assistant.getSnapshot().proposal?.option).toBe(2);
    expect(host.proposed.map(radiusOf).at(-1)).toBe(30);

    assistant.accept();
    expect(host.accepted).toBe(1);
    await Promise.resolve();
    expect(client.outcomes.at(-1)).toEqual([9, "accepted"]);
    expect(client.options.at(-1)).toBe(2);
  });

  test("a revision refines the option shown", async () => {
    const { assistant, client } = await signedIn();
    client.answer = {
      request: 9,
      reply: "Two circles.",
      intent: circle(10),
      alternatives: [circle(20)],
      allowance: allowance(99),
    };
    await assistant.ask("two options for a circle");
    assistant.showOption(1);
    assistant.revise();
    await assistant.ask("move it right");
    expect(client.asked.at(-1)?.request.previous).toEqual({
      prompt: "two options for a circle",
      intent: circle(20),
    });
  });

  test("on Free, one option and how many more Pro shows", async () => {
    const { assistant, client } = await signedIn();
    client.answer = {
      request: 9,
      reply: "Three circles.",
      intent: circle(10),
      alternatives: [],
      more: { count: 2, needs: { plan: "pro", feature: "alternatives" } },
      allowance: allowance(99),
    };
    await assistant.ask("three options for a circle");
    expect(assistant.getSnapshot().proposal).toMatchObject({
      option: 0,
      options: 1,
      more: { count: 2, needs: { plan: "pro" } },
    });
  });

  test("an option the engine stops says why where it is shown, and cannot be accepted", async () => {
    const { assistant, client, host } = await signedIn();
    client.answer = {
      request: 9,
      reply: "Two circles.",
      intent: circle(10),
      alternatives: [circle(20)],
      allowance: allowance(99),
    };
    await assistant.ask("two options");
    host.stopped = "operation 0: the circle does not fit";
    assistant.showOption(1);
    expect(assistant.getSnapshot().proposal).toMatchObject({
      option: 1,
      error: "operation 0: the circle does not fit",
    });
    assistant.accept();
    expect(host.accepted).toBe(0);
    expect(client.explained).toEqual([]);
  });
});

describe("a picture with a request (#529)", () => {
  const PLAN: MadePicture = {
    name: "plan.png",
    bytes: new Uint8Array([1, 2, 3]),
    mediaType: "image/png",
    width: 40,
    height: 30,
  };
  const SHOWN = { name: "plan.png", width: 40, height: 30, url: "data:image/png;base64,AQID" };
  const IMAGE = { media_type: "image/png", width: 40, height: 30, data: "AQID" };

  async function attached() {
    const all = await signedIn();
    all.host.picks = PLAN;
    await all.assistant.attach();
    return all;
  }

  test("is sent only after consent, with that request and no other", async () => {
    const { assistant, client, host } = await attached();
    expect(assistant.getSnapshot().attachment).toEqual(SHOWN);

    // Nothing is selected, and still the user is asked before anything goes.
    await assistant.ask("trace this");
    expect(client.asked).toEqual([]);
    expect(assistant.getSnapshot().consent).toMatchObject({
      prompt: "trace this",
      picture: SHOWN,
    });
    // What the consent shows cannot be changed under it.
    assistant.detach();
    host.picks = { ...PLAN, name: "other.png" };
    await assistant.attach();
    expect(assistant.getSnapshot().attachment).toEqual(SHOWN);

    await assistant.sendWithout();
    expect(client.asked).toHaveLength(1);
    expect(client.asked[0]?.request.image).toEqual(IMAGE);
    expect(client.asked[0]?.request.context).toBeUndefined();
    // The proposal gets the picture for its underlay; the panel shows it with the request.
    expect(host.pictures).toEqual([PLAN]);
    expect(assistant.getSnapshot().turns[0]).toEqual({
      role: "you",
      text: "trace this",
      picture: SHOWN,
    });

    // Dropped: the next request goes alone, unasked, its history without it.
    expect(assistant.getSnapshot().attachment).toBeUndefined();
    await assistant.ask("a circle");
    expect(assistant.getSnapshot().consent).toBeUndefined();
    expect(client.asked).toHaveLength(2);
    expect(client.asked[1]?.request.image).toBeUndefined();
    expect(JSON.stringify(client.asked[1]?.request)).not.toContain("AQID");
    expect(host.pictures[1]).toBeUndefined();
  });

  test("a cancelled consent sends nothing and keeps it; it can be taken off", async () => {
    const { assistant, client } = await attached();
    await assistant.ask("trace this");
    assistant.cancelConsent();
    expect(client.asked).toEqual([]);
    expect(assistant.getSnapshot().attachment).toEqual(SHOWN);
    assistant.detach();
    expect(assistant.getSnapshot().attachment).toBeUndefined();
    await assistant.ask("a circle");
    expect(client.asked[0]?.request.image).toBeUndefined();
  });

  test("goes with the selection's context, or without it", async () => {
    const { assistant, client, host } = await attached();
    host.context = {
      layers: ["0"],
      objects: [{ id: 4, kind: "Line", geometry: "from 0,0 to 1,0" }],
      parameters: [],
      leftOut: 0,
      groups: [],
    };
    await assistant.ask("trace this");
    await assistant.sendWithContext();
    expect(client.asked[0]?.request).toMatchObject({
      image: IMAGE,
      context: { layers: ["0"], objects: [{ id: 4 }] },
    });
    await assistant.attach();
    await assistant.ask("trace this");
    await assistant.sendWithout();
    expect(client.asked[1]?.request.image).toEqual(IMAGE);
    expect(client.asked[1]?.request.context).toBeUndefined();
  });

  test("a request refused or lost leaves it attached, to ask again with", async () => {
    const { assistant, client } = await attached();
    client.answer = new AiError(
      "plan",
      "Sending an image with a request is part of Pro.",
      undefined,
      { plan: "pro", feature: "images" },
    );
    await assistant.ask("trace this");
    await assistant.sendWithout();
    expect(assistant.getSnapshot()).toMatchObject({
      attachment: SHOWN,
      error: { kind: "plan", needs: { plan: "pro", feature: "images" } },
    });
  });

  test("a revision keeps the picture of the request it revises, without sending it again", async () => {
    const { assistant, client, host } = await attached();
    await assistant.ask("trace this");
    await assistant.sendWithout();
    assistant.revise();
    await assistant.ask("thicker walls");
    expect(client.asked[1]?.request.image).toBeUndefined();
    expect(client.asked[1]?.request.previous).toEqual({ prompt: "trace this", intent: CIRCLE });
    expect(host.pictures).toEqual([PLAN, PLAN]);
  });

  test("each option of a request is proposed over its picture", async () => {
    const { assistant, client, host } = await attached();
    client.answer = {
      request: 1,
      reply: "Two ways.",
      intent: CIRCLE,
      alternatives: [CIRCLE],
      allowance: allowance(99),
    };
    await assistant.ask("trace this");
    await assistant.sendWithout();
    assistant.showOption(1);
    expect(host.pictures).toEqual([PLAN, PLAN]);
  });

  test("none picked attaches none; one that cannot be read, or is too large, says why", async () => {
    const { assistant, host } = await signedIn();
    await assistant.attach();
    expect(assistant.getSnapshot().attachment).toBeUndefined();
    expect(assistant.getSnapshot().error).toBeUndefined();
    host.picks = new Error("the browser cannot read it as a picture");
    await assistant.attach();
    expect(assistant.getSnapshot().error).toEqual({
      kind: "invalid",
      message: "The picture could not be attached: the browser cannot read it as a picture.",
    });
    host.picks = { ...PLAN, bytes: new Uint8Array(8 * 1024 * 1024 + 1) };
    await assistant.attach();
    expect(assistant.getSnapshot().attachment).toBeUndefined();
    expect(assistant.getSnapshot().error?.message).toContain("over 8 MB");
  });

  test("signing out drops it, and one picked for the account before lands nowhere", async () => {
    const { assistant } = await attached();
    await assistant.signOut();
    expect(assistant.getSnapshot().attachment).toBeUndefined();

    const again = await signedIn();
    let settle!: (picture: MadePicture) => void;
    again.host.pickPicture = () => new Promise((resolve) => (settle = resolve));
    const picking = again.assistant.attach();
    await again.assistant.signOut();
    settle(PLAN);
    await picking;
    expect(again.assistant.getSnapshot().attachment).toBeUndefined();
  });
});
