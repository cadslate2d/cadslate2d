// The AI panel (ADR-0037, #260): the one sanctioned "AI sidebar" of DESIGN
// §45, docked beside Layers and Properties. Signing in, the exchange, the
// consent for drawing context, and the proposal on the canvas with Accept,
// Revise, and Reject. It shows what the assistant holds — text — and never
// the drawing: the proposal lives in the engine's session.
import {
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import type { AiAssistant, AiSnapshot, ShownPicture } from "../app/ai-assistant";
import { composes } from "../app/key-routing";
import { PROMPT_LIMIT, promptLength, type Trail } from "../app/ai-client";

/** How many selected objects the consent lists before "and N more". */
const LISTED = 12;

export function resetDate(iso: string): string {
  return new Date(iso).toLocaleDateString(undefined, {
    day: "numeric",
    month: "long",
    timeZone: "UTC",
  });
}

/** How long a request has been out, as the panel counts it: `47s`, `1m 05s`. */
export function elapsed(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  if (whole < 60) return `${whole}s`;
  const minutes = Math.floor(whole / 60);
  return `${minutes}m ${String(whole % 60).padStart(2, "0")}s`;
}

/**
 * How an answer was checked (#363), collapsed under its proposal: what was
 * read from the request, each requirement met or not (#362), why the model
 * was asked again, and what still departs from the request.
 */
function HowChecked({ trail }: { trail: Trail }) {
  const { stated, rounds, checked, departs } = trail;
  if (stated.length + rounds.length + checked.length + departs.length === 0) return null;
  const met = checked.filter((c) => c.met).length;
  const gist = [
    checked.length > 0 ? `${met} of ${checked.length} requirements met` : undefined,
    rounds.length > 0
      ? `asked ${rounds.length + 1} times`
      : checked.length > 0
        ? "asked once"
        : undefined,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <details className="ai__trail" data-testid="ai-trail">
      <summary>How this was checked{gist ? ` — ${gist}` : ""}</summary>
      {stated.length > 0 && (
        <p className="ai__note">Read from your request: {stated.join(" · ")}</p>
      )}
      {checked.length > 0 && (
        <ul className="ai__checklist" data-testid="ai-checklist">
          {checked.map((c, index) => (
            <li key={index} className={c.met ? "ai__check--met" : "ai__check--unmet"}>
              <span aria-label={c.met ? "met" : "not met"}>{c.met ? "✓" : "✗"}</span> {c.says}
              {!c.met && c.found ? ` — ${c.found}` : ""}
            </li>
          ))}
        </ul>
      )}
      {rounds.length > 0 && (
        <>
          <p className="ai__note">Sent back to the model before you saw it:</p>
          <ol className="ai__steps">
            {rounds.map((findings, index) => (
              <li key={index}>{findings.join(" ")}</li>
            ))}
          </ol>
        </>
      )}
      {departs.length > 0 && <p className="ai__note">Still not as asked: {departs.join(" ")}</p>}
    </details>
  );
}

/** Copies a turn's words; says "Copied" a moment once they are. */
function Copy({ assistant, text }: { assistant: AiAssistant; text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const back = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(back);
  }, [copied]);
  return (
    <button
      type="button"
      className="ai__copy"
      data-testid="ai-copy"
      onClick={() => void assistant.copy(text).then((done) => done && setCopied(true))}
    >
      {copied ? "Copied" : "Copy"}
    </button>
  );
}

/** A request's picture (#529): small, with its name and its size. */
function Picture({ picture, children }: { picture: ShownPicture; children?: ReactNode }) {
  return (
    <figure className="ai__picture" data-testid="ai-picture">
      <img className="ai__thumbnail" src={picture.url} alt={picture.name} />
      <figcaption className="ai__picture-name">
        {picture.name}
        <span className="ai__picture-size">
          {picture.width} × {picture.height} pixels
        </span>
      </figcaption>
      {children}
    </figure>
  );
}

/**
 * "Thinking…" with the seconds since the request went out, counted from
 * when it is shown: a sheet takes a minute or two, and a count that moves
 * says the request has not hung.
 */
function Thinking() {
  const [started] = useState(() => Date.now());
  const [now, setNow] = useState(started);
  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, []);
  return (
    <li className="ai__turn ai__turn--notice ai__thinking" data-testid="ai-thinking">
      <span className="ai__thinking-dot" aria-hidden="true" />
      Thinking…{" "}
      <span className="ai__thinking-time" data-testid="ai-thinking-time">
        {elapsed((now - started) / 1000)}
      </span>
    </li>
  );
}

/**
 * Keys typed into the panel's fields are the panel's: the command line does
 * not see them. Keys pressed on its buttons go on to the command line, so
 * U after Accept undoes, as it would anywhere else.
 */
const keep = (event: KeyboardEvent) => {
  const target = event.target as HTMLElement;
  if (target.closest("input, textarea, select")) event.stopPropagation();
};

/** A plan's name as the panel shows it. */
export const planName = (plan: string) =>
  plan === "pro" ? "Pro" : plan === "free" ? "Free" : plan;

export function AiPanel({
  assistant,
  privacyUrl,
  pricingUrl,
}: {
  assistant: AiAssistant;
  privacyUrl?: string;
  /** The service's page of the plans and their prices (ADR-0002). */
  pricingUrl?: string;
}) {
  const snapshot = useSyncExternalStore(assistant.subscribe, assistant.getSnapshot);
  return (
    <aside
      className="ai"
      aria-label="AI Assistant"
      onKeyDown={keep}
      data-testid="ai-panel"
      data-dock="ai"
    >
      <div className="ai__header">
        <h2 className="ai__title">AI Assistant</h2>
        {snapshot.status === "signed-in" && snapshot.allowance && (
          <span className="ai__allowance" data-testid="ai-allowance">
            {planName(snapshot.allowance.plan)} · {snapshot.allowance.remaining} of{" "}
            {snapshot.allowance.allowance} left · resets {resetDate(snapshot.allowance.resetsAt)}
          </span>
        )}
      </div>
      <div className="ai__body">
        <Body
          assistant={assistant}
          snapshot={snapshot}
          privacyUrl={privacyUrl}
          pricingUrl={pricingUrl}
        />
      </div>
    </aside>
  );
}

function Body({
  assistant,
  snapshot,
  privacyUrl,
  pricingUrl,
}: {
  assistant: AiAssistant;
  snapshot: AiSnapshot;
  privacyUrl?: string;
  pricingUrl?: string;
}) {
  const privacy = privacyUrl && (
    <a
      className="ai__link"
      href={privacyUrl}
      target="_blank"
      rel="noreferrer"
      data-testid="ai-privacy"
    >
      What is sent and kept
    </a>
  );
  switch (snapshot.status) {
    case "unconfigured":
      return (
        <p className="ai__note" data-testid="ai-unconfigured">
          This copy of CadSlate2D has no AI service. Everything else works without it; a build made
          with an AI service address (<code>VITE_AI_SERVICE_URL</code>) offers it here.
        </p>
      );
    case "starting":
      return <p className="ai__note">Checking your sign-in…</p>;
    case "unreached":
      return (
        <div className="ai__section" data-testid="ai-unreached">
          <Problem assistant={assistant} snapshot={snapshot} />
          <p className="ai__note">
            You are still signed in as <strong>{snapshot.email}</strong>. The panel asks the service
            again when you come back to this window.
          </p>
          <div className="ai__actions">
            <button
              type="button"
              className="ai__button ai__button--primary"
              onClick={() => void assistant.refresh()}
            >
              Try again
            </button>
            <button type="button" className="ai__button" onClick={() => void assistant.signOut()}>
              Sign out
            </button>
          </div>
        </div>
      );
    case "signed-out":
      return <SignIn assistant={assistant} snapshot={snapshot} privacy={privacy} />;
    case "link-sent":
      return (
        <div className="ai__section" data-testid="ai-link-sent">
          <p className="ai__note">
            A sign-in link is on its way to <strong>{snapshot.email}</strong>. It works once, for 15
            minutes, in this browser.
          </p>
          <button type="button" className="ai__button" onClick={() => assistant.restartSignIn()}>
            Use another address
          </button>
        </div>
      );
    case "signed-in":
      return <Conversation assistant={assistant} snapshot={snapshot} pricingUrl={pricingUrl} />;
  }
}

function SignIn({
  assistant,
  snapshot,
  privacy,
}: {
  assistant: AiAssistant;
  snapshot: AiSnapshot;
  privacy: ReactNode;
}) {
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const email = new FormData(event.currentTarget).get("email");
    if (typeof email === "string" && email.trim()) void assistant.requestLink(email);
  };
  return (
    <form className="ai__section" onSubmit={submit} data-testid="ai-sign-in">
      <p className="ai__note">
        Describe what to draw or change, and the AI proposes it on the canvas for you to accept. It
        is optional: drafting needs no account. Sign in with your email to use it.
      </p>
      <label className="ai__label" htmlFor="ai-email">
        Email
      </label>
      <input
        id="ai-email"
        className="ai__input"
        name="email"
        type="email"
        autoComplete="email"
        required
        disabled={snapshot.busy}
      />
      <button type="submit" className="ai__button ai__button--primary" disabled={snapshot.busy}>
        Email me a sign-in link
      </button>
      <Problem assistant={assistant} snapshot={snapshot} />
      {privacy}
    </form>
  );
}

export function Problem({
  assistant,
  snapshot,
  pricingUrl,
}: {
  assistant: AiAssistant;
  snapshot: AiSnapshot;
  pricingUrl?: string;
}) {
  if (!snapshot.error) return null;
  const onFree = snapshot.allowance?.plan === "free";
  return (
    <div className="ai__error" role="alert" data-testid="ai-error" data-kind={snapshot.error.kind}>
      <p className="ai__error-text">
        {snapshot.error.message}
        {snapshot.error.kind === "limit" && snapshot.allowance && (
          <>
            {" "}
            They come back on {resetDate(snapshot.allowance.resetsAt)}
            {onFree ? "; Pro has more each month." : "."}
          </>
        )}
      </p>
      {(snapshot.error.kind === "plan" || (snapshot.error.kind === "limit" && onFree)) && (
        <Upgrade assistant={assistant} snapshot={snapshot} pricingUrl={pricingUrl} />
      )}
    </div>
  );
}

/** The way to Pro: Stripe Checkout, opened beside the app (ADR-0002). */
export function Upgrade({
  assistant,
  snapshot,
  pricingUrl,
}: {
  assistant: AiAssistant;
  snapshot: AiSnapshot;
  pricingUrl?: string;
}) {
  const plans = pricingUrl && (
    <a className="ai__link" href={pricingUrl} target="_blank" rel="noreferrer">
      Plans and prices
    </a>
  );
  if (snapshot.billing && !snapshot.billing.available) {
    return (
      <p className="ai__note" data-testid="ai-upgrade">
        Pro cannot be bought here yet. {plans}
      </p>
    );
  }
  return (
    <div className="ai__upgrade" data-testid="ai-upgrade">
      <div className="ai__actions">
        <button
          type="button"
          className="ai__button ai__button--primary"
          disabled={snapshot.busy}
          onClick={() => void assistant.upgrade("month")}
        >
          Upgrade to Pro, monthly
        </button>
        <button
          type="button"
          className="ai__button"
          disabled={snapshot.busy}
          onClick={() => void assistant.upgrade("year")}
        >
          Yearly
        </button>
      </div>
      <p className="ai__note">Payment opens in a new tab; your drawing stays here. {plans}</p>
    </div>
  );
}

function Conversation({
  assistant,
  snapshot,
  pricingUrl,
}: {
  assistant: AiAssistant;
  snapshot: AiSnapshot;
  pricingUrl?: string;
}) {
  const [text, setText] = useState("");
  // A request suggested — a tutorial's example — is put in the prompt,
  // unsent, as it is rendered; then taken from the assistant, and the
  // prompt focused to read and change it.
  const prompt = useRef<HTMLTextAreaElement>(null);
  const suggested = snapshot.suggested;
  const [placed, setPlaced] = useState<string | undefined>(undefined);
  if (suggested !== placed) {
    setPlaced(suggested);
    if (suggested !== undefined) setText(suggested);
  }
  useEffect(() => {
    if (suggested === undefined) return;
    assistant.takeSuggestion();
    prompt.current?.focus();
  }, [assistant, suggested]);
  // Up and Down step through the requests already made, as a command
  // line's history does: `recalled` is how far back, 0 the draft.
  const [recalled, setRecalled] = useState(0);
  const [draft, setDraft] = useState("");
  const asked = snapshot.turns.filter((turn) => turn.role === "you").map((turn) => turn.text);
  const atLimit = snapshot.allowance?.remaining === 0;
  /** Nothing can be asked now: an answer or a consent is awaited, or the month's actions are used. */
  const waiting = snapshot.busy || snapshot.consent !== undefined || atLimit;
  // The newest of the exchange stays in view as it grows.
  const scroll = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const scroller = scroll.current;
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  }, [snapshot.turns.length, snapshot.proposal, snapshot.consent, snapshot.busy, snapshot.error]);
  // The proposal is shown where its answer came: the turns before it,
  // then it, then what was said after — a revision asked of it.
  const at = Math.min(snapshot.proposal?.at ?? snapshot.turns.length, snapshot.turns.length);
  // A request made and a reply can be copied, to reuse or keep; a notice cannot.
  const turn = (each: AiSnapshot["turns"][number], index: number) => (
    <li key={index} className={`ai__turn ai__turn--${each.role}`} data-role={each.role}>
      <span className="ai__turn-text">{each.text}</span>
      {each.picture && <Picture picture={each.picture} />}
      {each.role !== "notice" && <Copy assistant={assistant} text={each.text} />}
    </li>
  );
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!text.trim()) return;
    void assistant.ask(text);
    setText("");
    setRecalled(0);
  };
  return (
    <>
      <div className="ai__scroll" ref={scroll}>
        <div className="ai__exchange" data-testid="ai-turns" aria-live="polite">
          <ol className="ai__turns">{snapshot.turns.slice(0, at).map(turn)}</ol>

          {snapshot.proposal && (
            <section className="ai__proposal" aria-label="Proposal" data-testid="ai-proposal">
              {snapshot.proposal.options > 1 && (
                <div className="ai__options" data-testid="ai-options">
                  <button
                    type="button"
                    className="ai__button ai__button--quiet"
                    aria-label="Previous option"
                    onClick={() => assistant.showOption(-1)}
                  >
                    ‹
                  </button>
                  <span className="ai__options-count">
                    Option {snapshot.proposal.option + 1} of {snapshot.proposal.options}
                  </span>
                  <button
                    type="button"
                    className="ai__button ai__button--quiet"
                    aria-label="Next option"
                    onClick={() => assistant.showOption(1)}
                  >
                    ›
                  </button>
                </div>
              )}
              <p className="ai__proposal-headline">{snapshot.proposal.headline}</p>
              {snapshot.proposal.operations.length > 0 && (
                <ol className="ai__steps">
                  {snapshot.proposal.operations.map((step, index) => (
                    <li key={index}>{step}</li>
                  ))}
                </ol>
              )}
              {snapshot.proposal.underlay && (
                <p className="ai__note" data-testid="ai-underlay">
                  The picture lies under the drawing by two points the AI read from it: check that
                  they agree. After Accept, <code>ALIGN</code> sets it exactly: pick the picture,
                  two points on it and where each belongs, and answer Yes to scale it.
                </p>
              )}
              {snapshot.proposal.revised && (
                <div className="ai__changed" data-testid="ai-changed">
                  {snapshot.proposal.revised.length === 0 ? (
                    <p className="ai__note">
                      The same as the proposal it revises: nothing changed.
                    </p>
                  ) : (
                    <>
                      <p className="ai__note">Changed from the proposal it revises:</p>
                      <ul className="ai__steps">
                        {snapshot.proposal.revised.map((change) => (
                          <li key={change}>{change}</li>
                        ))}
                      </ul>
                      <p className="ai__note">Everything else is as it was.</p>
                    </>
                  )}
                </div>
              )}
              {snapshot.proposal.trail && <HowChecked trail={snapshot.proposal.trail} />}
              {snapshot.proposal.error && <p className="ai__error">{snapshot.proposal.error}</p>}
              <div className="ai__actions">
                <button
                  type="button"
                  className="ai__button ai__button--primary"
                  disabled={snapshot.proposal.error !== undefined}
                  onClick={() => assistant.accept()}
                >
                  Accept
                </button>
                <button type="button" className="ai__button" onClick={() => assistant.revise()}>
                  Revise
                </button>
                <button type="button" className="ai__button" onClick={() => assistant.reject()}>
                  Reject
                </button>
              </div>
              {snapshot.revising !== undefined && (
                <p className="ai__note" data-testid="ai-revising">
                  Say how to change it: the next request refines this one.
                </p>
              )}
              {snapshot.proposal.more && (
                <div className="ai__more" data-testid="ai-more">
                  <p className="ai__note">
                    Pro shows {snapshot.proposal.more.count} more{" "}
                    {snapshot.proposal.more.count === 1 ? "option" : "options"} for this request.
                  </p>
                  <Upgrade assistant={assistant} snapshot={snapshot} pricingUrl={pricingUrl} />
                </div>
              )}
            </section>
          )}

          {(at < snapshot.turns.length || snapshot.busy) && (
            <ol className="ai__turns">
              {snapshot.turns.slice(at).map((each, index) => turn(each, at + index))}
              {snapshot.busy && <Thinking />}
            </ol>
          )}
        </div>

        {snapshot.consent && <Consent assistant={assistant} consent={snapshot.consent} />}

        <Problem assistant={assistant} snapshot={snapshot} pricingUrl={pricingUrl} />
        {atLimit && !snapshot.error && snapshot.allowance && (
          <div className="ai__error" role="status" data-testid="ai-limit">
            <p className="ai__error-text">
              You have used this month&apos;s {snapshot.allowance.allowance} AI actions. They come
              back on {resetDate(snapshot.allowance.resetsAt)}
              {snapshot.allowance.plan === "free" ? "; Pro has more each month" : ""}. Drafting is
              unaffected.
            </p>
            {snapshot.allowance.plan === "free" && (
              <Upgrade assistant={assistant} snapshot={snapshot} pricingUrl={pricingUrl} />
            )}
          </div>
        )}
      </div>
      <div className="ai__footer">
        <form className="ai__ask" onSubmit={submit}>
          {snapshot.attachment && !snapshot.consent && (
            <div data-testid="ai-attachment">
              <Picture picture={snapshot.attachment}>
                <button
                  type="button"
                  className="ai__button ai__button--quiet"
                  aria-label={`Remove ${snapshot.attachment.name}`}
                  disabled={waiting}
                  onClick={() => assistant.detach()}
                >
                  ✕
                </button>
              </Picture>
            </div>
          )}
          <label className="ai__label" htmlFor="ai-prompt">
            {snapshot.revising !== undefined
              ? "How should it change?"
              : "What should be drawn or changed?"}
          </label>
          <textarea
            id="ai-prompt"
            ref={prompt}
            className="ai__input ai__prompt"
            rows={3}
            value={text}
            disabled={waiting}
            placeholder="A 120 × 80 plate with a hole of Ø10 at each corner"
            aria-describedby="ai-prompt-count"
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => {
              // An input method's Enter accepts a word, and its arrows choose one.
              if (composes(event.nativeEvent)) return;
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                event.currentTarget.form?.requestSubmit();
                setRecalled(0);
                return;
              }
              // On the first line, Up recalls the request before; on the
              // last, Down the one after, and then what was being typed.
              const field = event.currentTarget;
              const before = field.value.slice(0, field.selectionStart);
              const after = field.value.slice(field.selectionEnd);
              const back =
                event.key === "ArrowUp" && !before.includes("\n") && recalled < asked.length;
              const forward = event.key === "ArrowDown" && !after.includes("\n") && recalled > 0;
              if (!back && !forward) return;
              event.preventDefault();
              if (recalled === 0) setDraft(text);
              const next = recalled + (back ? 1 : -1);
              setRecalled(next);
              setText(next === 0 ? draft : (asked[asked.length - next] ?? ""));
            }}
          />
          <div className="ai__ask-row">
            <button
              type="submit"
              className="ai__button ai__button--primary"
              disabled={waiting || !text.trim()}
            >
              Ask
            </button>
            <button
              type="button"
              className="ai__button"
              title="A photograph, a scan, or a page of a PDF for the AI to draw from"
              disabled={waiting}
              onClick={() => void assistant.attach()}
            >
              Attach picture…
            </button>
            <PromptCount text={text} limit={snapshot.allowance?.promptLimit ?? PROMPT_LIMIT} />
          </div>
        </form>
      </div>
    </>
  );
}

/**
 * What would go with a request, for the user to agree to before anything is
 * sent (ADR-0037, #260): the selection's context, the picture attached
 * (#529), or both.
 */
function Consent({
  assistant,
  consent,
}: {
  assistant: AiAssistant;
  consent: NonNullable<AiSnapshot["consent"]>;
}) {
  const { context, picture } = consent;
  const selection = context.objects.length > 0;
  return (
    <section
      className="ai__consent"
      aria-label={selection ? "Send drawing context?" : "Send the picture?"}
      data-testid="ai-consent"
    >
      {selection && (
        <>
          <p className="ai__note">
            Send these with your request, so the AI can act on them? They are used for this request
            only, and not kept.
          </p>
          <ul className="ai__context">
            {context.objects.slice(0, LISTED).map((object) => (
              <li key={object.id}>
                <strong>{object.kind}</strong> {object.geometry}
                {object.layer ? ` · layer ${object.layer}` : ""}
              </li>
            ))}
            {context.objects.length > LISTED && <li>and {context.objects.length - LISTED} more</li>}
            {context.leftOut > 0 && <li>{context.leftOut} more selected are left out</li>}
            {context.parameters.map((parameter) => (
              <li key={parameter}>
                <strong>parameter</strong> {parameter}
              </li>
            ))}
            {context.groups.map((group) => (
              <li key={group.name}>
                <strong>group {group.name}</strong> {group.members} objects
                {group.description ? ` · ${group.description}` : ""}
              </li>
            ))}
            <li>
              <strong>layers</strong> {context.layers.join(", ")}
            </li>
          </ul>
        </>
      )}
      {/* Last, beside the buttons: in a short panel what scrolls away is the list. */}
      {picture && (
        <>
          <Picture picture={picture} />
          <p className="ai__note">
            This image will be sent to the AI provider with this request, and not stored by the
            service.
          </p>
        </>
      )}
      <div className="ai__actions">
        {selection && (
          <button
            type="button"
            className="ai__button ai__button--primary"
            onClick={() => void assistant.sendWithContext()}
          >
            Send with these
          </button>
        )}
        <button
          type="button"
          className={`ai__button${selection ? "" : " ai__button--primary"}`}
          onClick={() => void assistant.sendWithout()}
        >
          {!picture
            ? "Send without"
            : selection
              ? "Send only the picture"
              : "Send with the picture"}
        </button>
        <button type="button" className="ai__button" onClick={() => assistant.cancelConsent()}>
          Cancel
        </button>
      </div>
    </section>
  );
}

/**
 * How much of the plan's longest request the prompt uses, counted as the
 * service counts it; past the limit it says so, and the service refuses.
 */
function PromptCount({ text, limit }: { text: string; limit: number }) {
  const used = promptLength(text);
  const over = used > limit;
  return (
    <span
      id="ai-prompt-count"
      className={`ai__count${over ? " ai__count--over" : ""}`}
      data-testid="ai-prompt-count"
    >
      {used} / {limit} characters
      {over && " — too long"}
    </span>
  );
}
