// The AI assistant behind the panel (ADR-0037, #260): signing in by an
// emailed link, asking, the consent for drawing context, the proposal's
// Accept, Revise, and Reject, and every state where the AI cannot answer.
//
// It holds the exchange as text, the picture a request goes with (#529), and
// the session token, nothing of the drawing: the proposal lives in the engine's session, the context is read
// from the engine when the user is asked about it and dropped after.

import { keptByBrowser } from "./browser-storage";
import type { Count } from "./counts";
import type { AiContext, ProposalSummary } from "../cad/engine";
import {
  AiError,
  type AiClient,
  type AiErrorKind,
  type AiRequest,
  type Exchange,
  type Allowance,
  type Billing,
  type PlanNeed,
  type RequestImage,
  type Trail,
  REQUEST_IMAGE_BYTES,
} from "./ai-client";
import { base64, type MadePicture } from "./pictures";

/** What the assistant needs of the app. */
export interface AssistantHost {
  aiContext(): AiContext;
  /** The drawing's unit suffix, or empty. */
  unit(): string;
  /** Proposes a document; `picture` is the one its request went with, for its underlay (#529). */
  propose(intent: string, picture?: MadePicture): void;
  /** A picture the user picks for a request, within what the service takes; none when they pick none. */
  pickPicture(): Promise<MadePicture | undefined>;
  /** Applies the proposal; or says why nothing was applied (#589). */
  acceptProposal(): string | undefined;
  rejectProposal(): void;
  /** The proposal waiting; none once the drawing or the space has changed. */
  proposalSummary(): ProposalSummary | undefined;
  /** Opens a page of the service's payment provider — Checkout, the billing portal — beside the app. */
  openPage(url: string): void;
  /** Puts `text` on the system clipboard: a request or a reply, copied. */
  copyText(text: string): Promise<void>;
  /** Adds one to an event the site counts, if it does (ADR-0043). */
  readonly count: Count;
}

/** Somewhere to keep the session between visits: the browser's storage, or a map in tests. */
export interface SessionStore {
  get(): string | undefined;
  set(value: string | undefined): void;
}

export type AiStatus =
  | "unconfigured" // this build has no AI service
  | "starting"
  | "signed-out"
  | "link-sent"
  | "unreached" // a session is kept, and the service did not answer for its account (#590)
  | "signed-in";

/** A picture that goes with a request, as the panel shows it (#529). */
export interface ShownPicture {
  readonly name: string;
  readonly width: number;
  readonly height: number;
  /** It as a data URL, for its thumbnail. */
  readonly url: string;
}

export interface Turn {
  readonly role: "you" | "ai" | "notice";
  readonly text: string;
  /** The picture that went with the request. */
  readonly picture?: ShownPicture;
}

export interface AiSnapshot {
  readonly status: AiStatus;
  readonly email?: string;
  readonly allowance?: Allowance;
  /** The account's subscription (ADR-0002). */
  readonly billing?: Billing;
  readonly turns: readonly Turn[];
  readonly busy: boolean;
  /** The picture attached to the next request (#529). */
  readonly attachment?: ShownPicture;
  /** A request waiting for the user to send its context, its picture, or neither. */
  readonly consent?: {
    readonly prompt: string;
    readonly context: AiContext;
    readonly picture?: ShownPicture;
  };
  /** The proposal on the canvas, and the service's record of it. */
  readonly proposal?: ProposalSummary & {
    readonly request: number;
    /** Where the conversation shows it: after this many turns, the answer that made it. */
    readonly at: number;
    /** For a revision: what it changed of the proposal it revises; empty when nothing (#358). */
    readonly revised?: readonly string[];
    /** How it was checked (#363). */
    readonly trail?: Trail;
    /** Which of the request's options is on the canvas, 0 the first, and how many there are (#10). */
    readonly option: number;
    readonly options: number;
    /** The options the plan does not hold: how many, and the plan they need. */
    readonly more?: { readonly count: number; readonly needs: PlanNeed };
  };
  /** The request Revise will refine. */
  readonly revising?: string;
  /**
   * A request to put in the prompt for the user to send or change — a
   * tutorial's example — until the panel takes it.
   */
  readonly suggested?: string;
  /** Why the last call failed, and what kind of failure it was. */
  readonly error?: {
    readonly kind: AiErrorKind;
    readonly message: string;
    /** For a feature the plan does not hold: the plan it needs. */
    readonly needs?: PlanNeed;
  };
}

/** A picture attached: as the engine takes it, as the service does, and as the panel shows it. */
interface Attachment {
  readonly picture: MadePicture;
  readonly image: RequestImage;
  readonly shown: ShownPicture;
}

function attachmentOf(picture: MadePicture): Attachment {
  const { name, mediaType, width, height } = picture;
  const data = base64(picture.bytes);
  return {
    picture,
    image: { media_type: mediaType, width, height, data },
    shown: { name, width, height, url: `data:${mediaType};base64,${data}` },
  };
}

interface Kept {
  session: string;
  email: string;
  expiresAt: string;
}

/** What is said when the service answers in a newer intent version than this page reads. */
export const STALE_PAGE =
  "This page is older than the AI service: reload it (Ctrl+Shift+R) to use the answer. A drawing not yet exported is offered back after the reload.";

/** Whether the engine refused a document for being of a version newer than it reads. */
function newerThanThisPage(error: string): boolean {
  const match = /version (\d+) is not read; this is version (\d+)/.exec(error);
  return match !== null && Number(match[1]) > Number(match[2]);
}

/** The most earlier turns the service takes with a request, and their size together. */
const HISTORY_TURNS = 10;
const HISTORY_CHARACTERS = 60_000;

/** The fragment a sign-in link opens the app with. */
const SIGN_IN = /(?:^#|&)ai-sign-in=([A-Za-z0-9_-]+)/;

/**
 * The fragment with the sign-in token taken out (#409): the parameters
 * around it, joined again after one `#`, wherever the token was among
 * them; nothing, when it was alone. One without a token is as it was.
 */
export function withoutSignIn(hash: string): string {
  if (!SIGN_IN.test(hash)) return hash === "#" ? "" : hash;
  const kept = hash
    .replace(/^#/, "")
    .split("&")
    .filter((parameter) => parameter !== "" && !parameter.startsWith("ai-sign-in="));
  return kept.length > 0 ? `#${kept.join("&")}` : "";
}

export class AiAssistant {
  #snapshot: AiSnapshot;
  readonly #listeners = new Set<() => void>();
  #kept: Kept | undefined;
  /** The request and document of the proposal on the canvas, and the picture it went with, for a revision. */
  #proposed: { prompt: string; intent: unknown; picture?: MadePicture } | undefined;
  /** The picture attached to the next request (#529): kept here only until it is answered. */
  #attachment: Attachment | undefined;
  /** The picture the consent shows: what is sent is what was shown. */
  #consented: Attachment | undefined;
  /** Every option of the request on the canvas: its document and the others (#10). */
  #options: readonly unknown[] = [];
  /** The conversation so far, oldest first, sent with each request; with the request each answered. */
  #history: { request: number; exchange: Exchange }[] = [];

  constructor(
    readonly host: AssistantHost,
    readonly client: AiClient | undefined,
    readonly store: SessionStore,
  ) {
    this.#snapshot = { status: client ? "starting" : "unconfigured", turns: [], busy: false };
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  readonly getSnapshot = (): AiSnapshot => this.#snapshot;

  #set(changes: Partial<AiSnapshot>): void {
    this.#snapshot = { ...this.#snapshot, ...changes };
    for (const listener of this.#listeners) listener();
  }

  /**
   * Says why a call failed. `changes` go with it: a call that made the
   * panel busy frees it, and no other does (#592).
   */
  #fail(error: unknown, changes: Partial<AiSnapshot> = {}): void {
    const failure =
      error instanceof AiError
        ? error
        : new AiError("unavailable", "Something went wrong with the AI. Try again.");
    if (failure.kind === "signed-out") this.#endSession();
    this.#set({
      ...changes,
      error: {
        kind: failure.kind,
        message: failure.message,
        ...(failure.needs ? { needs: failure.needs } : {}),
      },
      ...(failure.allowance ? { allowance: failure.allowance } : {}),
    });
  }

  #keep(kept: Kept): void {
    this.#kept = kept;
    this.store.set(JSON.stringify(kept));
  }

  #forget(): void {
    this.#kept = undefined;
    this.store.set(undefined);
  }

  /**
   * Starts: a sign-in link's token in `hash` is spent for a session, or a
   * kept session is checked — without a link, or when the service refuses
   * the link, which says nothing of a session kept from before. Returns the
   * hash without the token, for the address bar.
   */
  async start(hash: string): Promise<string> {
    if (!this.client) return hash;
    const token = SIGN_IN.exec(hash)?.[1];
    const rest = withoutSignIn(hash);
    /** The service's refusal of the link: said whatever comes of the kept session. */
    let refused: AiError | undefined;
    try {
      if (token) {
        try {
          const opened = await this.client.openSession(token);
          this.host.count("ai-sign-in");
          this.#keep(opened);
        } catch (error) {
          if (!(error instanceof AiError && error.kind === "signed-out")) throw error;
          refused = error;
        }
      }
      if (!token || refused) {
        const text = this.store.get();
        const kept = text ? (JSON.parse(text) as Kept) : undefined;
        if (!kept || Date.parse(kept.expiresAt) <= Date.now()) {
          this.#forget();
          this.#set({ status: "signed-out" });
          if (refused) this.#fail(refused);
          return rest;
        }
        this.#kept = kept;
      }
      await this.#refreshAccount();
      const { status, email } = this.#snapshot;
      if (refused && status === "signed-in") {
        const message = `${refused.message} You are still signed in as ${email}.`;
        this.#set({ error: { kind: "invalid", message } });
      }
    } catch (error) {
      if (this.#kept && !(error instanceof AiError && error.kind === "signed-out")) {
        // The service did not answer, which signs no one out: `refresh`
        // asks again (#590).
        this.#set({ status: "unreached", email: this.#kept.email });
        this.#fail(error);
        const problem = this.#snapshot.error;
        if (refused && problem) {
          const message = `${refused.message} ${problem.message}`;
          this.#set({ error: { ...problem, message } });
        }
      } else {
        // A session the service refuses is over. One kept from before a
        // link that the service did not answer for is there for the next
        // visit.
        if (this.#kept) this.#forget();
        this.#set({ status: "signed-out" });
        if (token) this.#fail(refused ?? error);
      }
    }
    return rest;
  }

  async #refreshAccount(): Promise<void> {
    if (!this.client || !this.#kept) return;
    const asker = this.#kept;
    const account = await this.client.account(asker.session);
    if (!this.#current(asker)) return;
    this.#set({
      status: "signed-in",
      email: account.email,
      allowance: account.allowance,
      billing: account.billing,
      error: undefined,
    });
  }

  /**
   * Reads the account again — when the user comes back from paying, say, or
   * after the service did not answer at the start (#590), which is over once
   * it does. A refusal for the plan goes once the plan holds it; other
   * problems stay.
   */
  async refresh(): Promise<void> {
    const { status } = this.#snapshot;
    if (!this.client || !this.#kept || (status !== "signed-in" && status !== "unreached")) return;
    const asker = this.#kept;
    const error = status === "signed-in" ? this.#snapshot.error : undefined;
    try {
      await this.#refreshAccount();
    } catch (failure) {
      if (!this.#current(asker)) return;
      // Read in the background: while a request is being answered, only that
      // the session is over is worth a word (#592).
      const over = failure instanceof AiError && failure.kind === "signed-out";
      if (over || !this.#snapshot.busy) this.#fail(failure);
      return;
    }
    if (!this.#current(asker)) return;
    const plan = this.#snapshot.allowance?.plan;
    if (error && !(error.kind === "plan" && plan === error.needs?.plan)) this.#set({ error });
  }

  /** Opens Stripe Checkout for Pro, paid each `interval`, beside the app. */
  async upgrade(interval: "month" | "year"): Promise<void> {
    const { client } = this;
    if (!client || !this.#kept) return;
    const session = this.#kept.session;
    await this.#openPage(async () => {
      const url = await client.checkout(session, interval);
      this.host.count("upgrade-open");
      return url;
    });
  }

  /** Opens the billing portal — the card, invoices, cancelling — beside the app. */
  async manage(): Promise<void> {
    const { client } = this;
    if (!client || !this.#kept) return;
    const session = this.#kept.session;
    await this.#openPage(() => client.portal(session));
  }

  async #openPage(address: () => Promise<string>): Promise<void> {
    this.#set({ busy: true });
    try {
      const url = await address();
      this.host.openPage(url);
      this.#set({ busy: false });
    } catch (error) {
      this.#fail(error, { busy: false });
    }
  }

  /** Emails a sign-in link to `email`. */
  async requestLink(email: string): Promise<void> {
    if (!this.client) return;
    this.#set({ busy: true, error: undefined });
    try {
      await this.client.requestLink(email.trim());
      this.#set({ status: "link-sent", email: email.trim(), busy: false });
    } catch (error) {
      this.#fail(error, { busy: false });
    }
  }

  /** Copies a turn's words — a request made, a reply — to the clipboard; whether it could. */
  async copy(text: string): Promise<boolean> {
    try {
      await this.host.copyText(text);
      return true;
    } catch {
      // A browser that refuses the clipboard: nothing is copied, nothing breaks.
      return false;
    }
  }

  /** Offers `text` for the prompt, unsent: the user reads it, changes it, asks. */
  suggest(text: string): void {
    this.#set({ suggested: text });
  }

  /** The suggestion, taken into the prompt once: gone from the snapshot. */
  takeSuggestion(): string | undefined {
    const text = this.#snapshot.suggested;
    if (text !== undefined) this.#set({ suggested: undefined });
    return text;
  }

  /** Back to the sign-in form, from "check your email". */
  restartSignIn(): void {
    this.#set({ status: "signed-out", error: undefined });
  }

  /**
   * Attaches a picture the user picks to the next request (#529), in place
   * of one attached before. Nothing is sent until the user agrees to it.
   */
  async attach(): Promise<void> {
    const asker = this.#kept;
    if (!asker || this.#snapshot.status !== "signed-in") return;
    if (this.#snapshot.busy || this.#snapshot.consent) return;
    this.#set({ error: undefined });
    let refused: string;
    try {
      const picture = await this.host.pickPicture();
      if (!picture || !this.#current(asker)) return;
      if (picture.bytes.length <= REQUEST_IMAGE_BYTES) {
        this.#attach(attachmentOf(picture));
        return;
      }
      refused = "it is over 8 MB; attach it as a JPEG, or lower the picture size in the settings";
    } catch (error) {
      if (!this.#current(asker)) return;
      refused = (error instanceof Error ? error.message : String(error)).replace(/\.+$/, "");
    }
    this.#set({
      error: { kind: "invalid", message: `The picture could not be attached: ${refused}.` },
    });
  }

  /** Takes the attached picture off the next request. */
  detach(): void {
    if (this.#snapshot.consent) return;
    this.#attach(undefined);
  }

  #attach(attachment: Attachment | undefined): void {
    this.#attachment = attachment;
    this.#set({ attachment: attachment?.shown });
  }

  /**
   * Asks: with objects selected or a picture attached, the user is shown
   * what would be sent with the request and decides; with neither, the
   * request goes alone.
   */
  async ask(prompt: string): Promise<void> {
    const text = prompt.trim();
    if (!text || this.#snapshot.busy || this.#snapshot.status !== "signed-in") return;
    const context = this.host.aiContext();
    const attachment = this.#attachment;
    if (context.objects.length > 0 || attachment) {
      this.#consented = attachment;
      this.#set({
        consent: { prompt: text, context, ...(attachment ? { picture: attachment.shown } : {}) },
        error: undefined,
      });
      return;
    }
    await this.#send(text, undefined, undefined);
  }

  /** The consent on screen, answered: taken off it, with the picture it showed. */
  #answered(): Attachment | undefined {
    const attachment = this.#consented;
    this.#consented = undefined;
    this.#set({ consent: undefined });
    return attachment;
  }

  /** The user agreed to send the context, and the picture if there is one, with the waiting request. */
  async sendWithContext(): Promise<void> {
    const consent = this.#snapshot.consent;
    if (!consent) return;
    const attachment = this.#answered();
    const { layers, objects, parameters, groups } = consent.context;
    await this.#send(
      consent.prompt,
      {
        layers,
        objects,
        ...(parameters.length > 0 ? { parameters } : {}),
        ...(groups.length > 0 ? { groups } : {}),
      },
      attachment,
    );
  }

  /**
   * The request goes without the drawing's context, but with the picture
   * the consent showed: a request that should go without it is cancelled,
   * and the picture taken off.
   */
  async sendWithout(): Promise<void> {
    const consent = this.#snapshot.consent;
    if (!consent) return;
    await this.#send(consent.prompt, undefined, this.#answered());
  }

  /** Neither: the request is dropped, and an attached picture waits for the next. */
  cancelConsent(): void {
    this.#answered();
  }

  async #send(
    prompt: string,
    context: AiRequest["context"],
    attachment: Attachment | undefined,
  ): Promise<void> {
    if (!this.client || !this.#kept) return;
    // A revision goes with the proposal it refines, which the answer replaces.
    const revised = this.#snapshot.revising !== undefined ? this.#proposed : undefined;
    const unit = this.host.unit();
    this.#set({
      busy: true,
      error: undefined,
      turns: [
        ...this.#snapshot.turns,
        { role: "you", text: prompt, ...(attachment ? { picture: attachment.shown } : {}) },
      ],
    });
    // The picture goes with this request and no other.
    if (attachment && this.#attachment === attachment) this.#attach(undefined);
    // What the answer's underlay shows: this request's picture, or that of
    // the request it revises.
    const picture = attachment?.picture ?? revised?.picture;
    // The account the request is asked in: an answer that comes back after
    // it was signed out of, or deleted, is no one's (#408).
    const asker = this.#kept;
    try {
      const answer = await this.client.interpret(asker.session, {
        prompt,
        ...(unit ? { unit } : {}),
        ...(context ? { context } : {}),
        ...(attachment ? { image: attachment.image } : {}),
        ...(revised ? { previous: { prompt: revised.prompt, intent: revised.intent } } : {}),
        ...(this.#history.length > 0 ? { history: this.#recent() } : {}),
      });
      if (!this.#current(asker)) {
        this.#set({ busy: false });
        return;
      }
      this.#history.push({
        request: answer.request,
        exchange: {
          prompt,
          reply: answer.reply,
          ...(answer.intent ? { intent: answer.intent } : {}),
          accepted: false,
        },
      });
      // A new answer replaces the proposal waiting: that one was not taken,
      // and where it was shown says so.
      const previous = this.#snapshot.proposal;
      const said = [...this.#snapshot.turns];
      if (previous) {
        this.host.rejectProposal();
        void this.#report(previous.request, "rejected");
        said.splice(Math.min(previous.at, said.length), 0, {
          role: "notice",
          text: `${previous.headline}: replaced by the answer below.`,
        });
      }
      const turns = [...said, { role: "ai" as const, text: answer.reply }];
      this.#options = answer.intent ? [answer.intent, ...answer.alternatives] : [];
      if (this.#options.length > 1) {
        // Options: the first on the canvas, the others a step away. One
        // the engine stops says why where it is shown.
        this.#set({ turns, busy: false, allowance: answer.allowance, revising: undefined });
        this.#show(prompt, answer.request, 0, picture, answer.more);
      } else if (answer.intent) {
        this.host.propose(JSON.stringify(answer.intent), picture);
        const summary = this.host.proposalSummary();
        if (summary?.error && newerThanThisPage(summary.error)) {
          this.#set({ turns, busy: false, allowance: answer.allowance, revising: undefined });
          this.#askForReload(answer.request);
          return;
        }
        if (summary?.error) {
          // The engine stopped it: nothing is proposed, and the AI says why.
          this.host.rejectProposal();
          this.#proposed = undefined;
          this.#set({
            turns,
            allowance: answer.allowance,
            revising: undefined,
            proposal: undefined,
          });
          await this.#explain(answer.request, summary.error);
          return;
        }
        this.#proposed = { prompt, intent: answer.intent, ...(picture ? { picture } : {}) };
        this.#set({
          turns,
          busy: false,
          allowance: answer.allowance,
          revising: undefined,
          proposal: summary
            ? {
                ...summary,
                request: answer.request,
                at: turns.length,
                option: 0,
                options: 1,
                ...(answer.revised ? { revised: answer.revised } : {}),
                ...(answer.trail ? { trail: answer.trail } : {}),
                ...(answer.more ? { more: answer.more } : {}),
              }
            : undefined,
        });
      } else {
        this.#proposed = undefined;
        this.#set({
          turns,
          busy: false,
          allowance: answer.allowance,
          revising: undefined,
          proposal: undefined,
        });
      }
    } catch (error) {
      if (!this.#current(asker)) {
        this.#set({ busy: false });
        return;
      }
      // Not answered: the picture is there to ask again with.
      if (attachment && !this.#attachment) this.#attach(attachment);
      this.#fail(error, { busy: false });
    }
  }

  /** Puts option `index` of `request` on the canvas, in place of the one there. */
  #show(
    prompt: string,
    request: number,
    index: number,
    picture: MadePicture | undefined,
    more?: { readonly count: number; readonly needs: PlanNeed },
  ): void {
    const intent = this.#options[index];
    if (this.#snapshot.proposal) this.host.rejectProposal();
    this.host.propose(JSON.stringify(intent), picture);
    const summary = this.host.proposalSummary();
    if (summary?.error && newerThanThisPage(summary.error)) {
      this.#askForReload(request);
      return;
    }
    this.#proposed = { prompt, intent, ...(picture ? { picture } : {}) };
    this.#remember(request, { intent });
    // Another option of the same request is shown where the first was.
    const shown = this.#snapshot.proposal;
    this.#set({
      proposal: summary
        ? {
            ...summary,
            request,
            at: shown?.request === request ? shown.at : this.#snapshot.turns.length,
            option: index,
            options: this.#options.length,
            ...(more ? { more } : {}),
          }
        : undefined,
    });
  }

  /**
   * The service answered `request` in an intent version this page predates:
   * no explanation from the AI helps, a reload does (#347). Nothing is
   * proposed, and the conversation says so.
   */
  #askForReload(request: number): void {
    this.host.rejectProposal();
    this.#proposed = undefined;
    this.#options = [];
    this.#set({
      proposal: undefined,
      turns: [...this.#snapshot.turns, { role: "notice", text: STALE_PAGE }],
    });
    void this.#report(request, "rejected");
  }

  /** Shows another of the request's options: `step` on from the one shown, round. */
  showOption(step: number): void {
    const proposal = this.#snapshot.proposal;
    if (!proposal || proposal.options < 2 || !this.#proposed) return;
    const index = (proposal.option + step + proposal.options) % proposal.options;
    const { prompt, picture } = this.#proposed;
    this.#show(prompt, proposal.request, index, picture, proposal.more);
  }

  /** Asks the AI why the engine stopped the proposal of `request`. */
  async #explain(request: number, reason: string): Promise<void> {
    if (!this.client || !this.#kept) return;
    const asker = this.#kept;
    let text: string;
    try {
      text = await this.client.explain(asker.session, request, reason);
    } catch {
      // Without the AI's words, the engine's own.
      text = `That could not be done: ${reason}.`;
    }
    if (!this.#current(asker)) {
      this.#set({ busy: false });
      return;
    }
    this.#set({ busy: false, turns: [...this.#snapshot.turns, { role: "ai", text }] });
  }

  /**
   * Whether `asker`, the account something was asked in, is still the one
   * signed in (#408): what comes back for an account signed out of, or
   * deleted, or signed in again, is no one's, and lands nowhere.
   */
  #current(asker: Kept): boolean {
    return this.#kept === asker;
  }

  /** Changes what the conversation says of `request`: the option shown, or that it was drawn. */
  #remember(request: number, change: Partial<Exchange>): void {
    const kept = [...this.#history].reverse().find((entry) => entry.request === request);
    if (kept) kept.exchange = { ...kept.exchange, ...change };
  }

  /**
   * The conversation to send: its last turns, as many as the service takes
   * (at most ten, and 60,000 characters together).
   */
  #recent(): Exchange[] {
    const recent: Exchange[] = [];
    let size = 0;
    for (const { exchange } of [...this.#history].reverse()) {
      size +=
        exchange.prompt.length +
        exchange.reply.length +
        (exchange.intent === undefined ? 0 : JSON.stringify(exchange.intent).length);
      if (recent.length === HISTORY_TURNS || size > HISTORY_CHARACTERS) break;
      recent.unshift(exchange);
    }
    return recent;
  }

  async #report(request: number, outcome: "accepted" | "rejected", option = 0): Promise<void> {
    if (!this.client || !this.#kept) return;
    // The record is for evaluation: a lost report changes nothing for the user.
    await this.client
      .reportOutcome(this.#kept.session, request, outcome, option)
      .catch(() => undefined);
  }

  /** Applies the proposal to the drawing, as one undo. */
  accept(): void {
    const proposal = this.#snapshot.proposal;
    if (!proposal || proposal.error) return;
    const refused = this.host.acceptProposal();
    if (refused !== undefined) {
      this.#withdraw(refused);
      return;
    }
    this.#remember(proposal.request, { accepted: true });
    this.#proposed = undefined;
    this.#options = [];
    this.#set({
      proposal: undefined,
      revising: undefined,
      turns: [...this.#snapshot.turns, { role: "notice", text: "Accepted: U undoes it." }],
    });
    void this.#report(proposal.request, "accepted", proposal.option);
  }

  /**
   * Takes the proposal off the panel once the engine no longer offers it:
   * the drawing or the space has changed since, or another drawing is open
   * (#589). Called whenever the app's state may have changed.
   */
  follow(): void {
    const { proposal } = this.#snapshot;
    if (!proposal || this.host.proposalSummary()) return;
    this.#withdraw(
      `${proposal.headline}: no longer offered, for the drawing or the space has changed. Ask again.`,
    );
  }

  /**
   * The proposal is gone and nothing of it was applied: `why` is said where
   * it was shown. It was no decision of the user's, so none is reported.
   */
  #withdraw(why: string): void {
    const turns = [...this.#snapshot.turns];
    const at = this.#snapshot.proposal?.at ?? turns.length;
    turns.splice(Math.min(at, turns.length), 0, { role: "notice", text: why });
    this.#proposed = undefined;
    this.#options = [];
    this.#set({ proposal: undefined, revising: undefined, turns });
  }

  /** Drops the proposal; the drawing never changed. */
  reject(): void {
    const proposal = this.#snapshot.proposal;
    if (!proposal) return;
    this.host.rejectProposal();
    this.#proposed = undefined;
    this.#options = [];
    this.#set({
      proposal: undefined,
      revising: undefined,
      turns: [...this.#snapshot.turns, { role: "notice", text: "Rejected: nothing changed." }],
    });
    void this.#report(proposal.request, "rejected");
  }

  /**
   * Keeps the proposal on the canvas for the next request to refine: what
   * the user types next is sent as a revision of the request that made it.
   */
  revise(): void {
    const proposal = this.#snapshot.proposal;
    if (!proposal) return;
    const last = [...this.#snapshot.turns].reverse().find((turn) => turn.role === "you");
    this.#set({ revising: last?.text ?? "" });
  }

  async signOut(): Promise<void> {
    const kept = this.#kept;
    this.#endSession();
    if (kept && this.client) await this.client.signOut(kept.session).catch(() => undefined);
  }

  /** Deletes the account and every record of it, then signs out. */
  async deleteAccount(): Promise<void> {
    if (!this.client || !this.#kept) return;
    this.#set({ busy: true, error: undefined });
    try {
      await this.client.deleteAccount(this.#kept.session);
      this.#endSession();
    } catch (error) {
      this.#fail(error, { busy: false });
    }
  }

  /**
   * The session is over, however it ended: signed out of, its account
   * deleted, or refused by the service, as one that expired is (#591).
   * Nothing of it stays: with only the sign-in form shown, a proposal left
   * on the canvas could be neither accepted nor rejected.
   */
  #endSession(): void {
    this.#forget();
    this.#endConversation();
    this.#set({
      status: "signed-out",
      email: undefined,
      allowance: undefined,
      billing: undefined,
      turns: [],
      busy: false,
      error: undefined,
    });
  }

  /** Drops the proposal and forgets the conversation: the account it was with is gone. */
  #endConversation(): void {
    this.#history = [];
    if (this.#snapshot.proposal) this.host.rejectProposal();
    this.#proposed = undefined;
    this.#options = [];
    this.#attachment = undefined;
    this.#consented = undefined;
    this.#set({
      proposal: undefined,
      revising: undefined,
      consent: undefined,
      attachment: undefined,
    });
  }
}

const SESSION_KEY = "cadslate2d.ai.session";

/** The session as the browser keeps it; one that keeps nothing signs in each visit. */
export const browserSessionStore: SessionStore = {
  get: () => keptByBrowser.read(SESSION_KEY) ?? undefined,
  set: (value) => keptByBrowser.write(SESSION_KEY, value ?? null),
};
