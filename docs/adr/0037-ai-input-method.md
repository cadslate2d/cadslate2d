# ADR-0037: Natural language is an optional input method, through a hosted service, a validated intent IR, and a previewed proposal

**Status:** Accepted (2026-10-21; records the product decisions the user made on 2026-10-19, accepted by the maintainer in #252)  
**Date:** 2026-10-21  
**Kind:** Product and architecture (amends DESIGN §3, §4, §8, §43, §44, §45, §46; the rule of ADR-0034 applied to a model)  
**Design refs:** §3, §4, §8, §15, §43, §44, §45, §46

## Context

CadSlate2D is a drafting workstation delivered as a website: free, local-first, account-free, with no required backend (DESIGN §3, §8). DESIGN rules out much of what AI would bring: "AI-first interaction" (§4), "AI chat sidebars" and "mandatory accounts" (§45), "no drawing upload" and "no drawing-content telemetry" (§43), "free to use" (§44), "no required backend" (§8). §46 says such constraints are not reopened without an ADR.

On 2026-10-19 the user asked for natural language as a way to drive the program, and decided its shape in a design discussion (epic #251): AI is an input method and not a design mode; a model never writes DXF or moves a vertex; the service is hosted and lives in its own private repository; accounts are for AI only; the prompt is sent, drawing context only after the user confirms that request; the panel is the one sidebar; without the service everything else works. Later milestones stand on it: constraints and constrained generation (M21), a floor-plan generator (M22), plans and billing (M23).

This ADR records those decisions, draws the line they leave untouched, and sets the one architecture rule that makes the rest safe.

## Decision

1. **AI is one more input method.** Mouse, keyboard, typed commands, menu macros — and natural language. A request goes:

   ```text
   natural language → the service interprets intent → an intent IR, validated → the command engine → a previewed proposal → Accept → an editable drawing → DXF or DWG
   ```

   The model's output is a program in a small language (`cad-intent`, #253): operations from a catalogue — draw, modify, layers and properties, dimension — with references to existing entities by the stable IDs the context gave out. The engine validates it against a versioned schema and limits, compiles each operation into a registered command and its answers, and runs them through `Session`'s one entry point (DESIGN §15), exactly as a menu macro is run (ADR-0034). File, host, and settings commands are not in the catalogue. **No model output reaches the document except as a validated IR compiled to registered commands.**

2. **Every result is a proposal** (#254). The IR runs against a scratch copy; the overlay draws what it would add, change, and remove; the document and its revision are untouched until the user accepts, and then the proposal is one transaction and one undo. Reject leaves no trace. A proposal holds the revision and the space it was computed against: once the drawing changes (an edit, U, REDO) or the session moves to another space, it describes another drawing, so it is no longer shown, the panel says so and takes it away, and Accept refuses it. Accept answers whether it applied the proposal, and why not: what was not applied is never told to the user or the service as accepted (#589). It also holds the view, selection, aids, and settings it was computed with, and Accept runs it with those again, then gives the user's back. A pick is the object it names (#593) — for a constraint, the point of it nearest the one given, however far, or its first where none is given — and "the selection" the same objects, however the user zoomed or selected since. Run again on Accept, an operation that fails where the preview did not takes the whole group back, and nothing is committed in part (#433). This is the rule that transient edits never touch the document, applied to a model.

3. **The service is hosted, optional, and elsewhere.** It lives in a private repository, `cadslate2d/cadslate2d-ai-service`: accounts, the model adapter, metering, what it keeps, the plans. This repository holds everything the app does with it: the IR, the panel, the constraints, the generators. A static build with no service configured has no AI at all, and the program does not change for it. Signed out, over the limit, or offline, the panel says why and everything else works.

4. **The boundary that stays.** Drafting, files, plotting, the generators as commands, and everything DESIGN §47 calls a successful v1 are free, local, account-free, and need no network. AI is off until the user opens the AI panel and signs in. An account is for AI only, and paying is for AI only.

5. **Privacy, per request.** The prompt is sent. Drawing context — the selection summary, the layers, what the request names — is sent only when a request needs it and only after the user confirms that request, shown what would go. Nothing is sent in the background. What the service keeps of a request is bounded and documented in its repository; drawing geometry is never stored there.

6. **The panel.** A dedicated AI panel beside Layers and Properties (#260) is the one sanctioned "AI sidebar": the prompt, the exchange, the proposal's steps, Accept, Revise, Reject, and the consent for context. Any language is understood, and replies come in the prompt's language.

7. **Quality is measured.** CI here replays recorded model outputs through the IR and the engine; the live evaluation against the model runs from the service repository, nightly, and reports success rates (#262).

## Alternatives considered

- **No AI.** DESIGN's default, and the product works without it. Rejected only because the user asked, and because the shape chosen keeps every property DESIGN protects: the drawing stays local, the drafting stays free, and the model stays outside the document.
- **AI as a design mode** — the model producing geometry, DXF, or edits directly. Rejected: invalid geometry, arbitrary actions, and no undo. The IR compiled to registered commands is the same single-entry-point rule the menus use, and the preview is the same rule transient edits use.
- **A model in the browser.** No account, no network, no service. Rejected for now: a model that reads intent well is far larger than the download budget (DESIGN §42), and the request still needs the engine's validation. The IR and the panel do not care where the model runs; a local model is an adapter, should one fit.
- **Accounts for the whole product**, or a "free tier" of drafting. Rejected: §45's mandatory accounts and account-gated drafting (§4) stay ruled out. The account is a key to one input method.
- **Sending drawing context with every request**, so the model always knows the drawing. Rejected: §43's "no drawing upload" becomes "no drawing upload the user did not confirm, request by request", and no further.
- **The service in this repository.** Rejected: it is a different work with different concerns — accounts, billing, what is kept — and ADR-0035's licence leaves it a separate, private work; the app works without it.

## Consequences

- **DESIGN is amended in this commit:** §3 (the wedge keeps "no mandatory account", with AI as the one optional, hosted, accountable input method); §4 ("AI-first interaction" stays ruled out; AI as an input method is not that); §8 (static hosting and no required backend stay; an optional hosted service is admitted for AI only); §43 (the default stays; what a confirmed AI request sends is stated); §44 (free to use stays for the product; paying is for AI only); §45 ("AI chat sidebars" become the one AI panel; "mandatory accounts" stay resisted); §46 lists this ADR. AGENTS.md gains the rule in a line and keeps the product constraints.
- **The roadmap** carries M20–M23 as planned on 2026-10-19.
- **New crates and calls:** `cad-intent` (pure Rust, placed by `scripts/check-boundaries.sh`); coarse WASM calls to propose, accept, reject, and summarise a proposal, each justified in the API snapshot test (ADR-0002).
- **New tests:** per-operation compile tests, a property test that any valid IR runs without a panic, a fuzz target on the IR parser, a snapshot of the schema, recorded replays in CI, e2e flows with a fake model, and an e2e test that context is never sent without consent.
- **What does not change:** everything else. A user who never opens the AI panel sees one more panel in the View menu and nothing more.

## As built

- **#362, #363 (M26).** An answer is held to its request item by item, and shown with how it was checked, after StructureClaw's traceable, artifact-checked workflow (arXiv 2607.14896), whose finding is that fluent output hides an incomplete result. Beside its document the model writes the request's measurable `requirements` — each in the request's words, with a check: a view by id at a scale, a dimension reading a value, a text, a count of closed outlines of a size, a layer with something on it (`cad_intent::Requirement`). The engine checks each on the document drawn as the review draws it (`cad_commands::requirements`); an unmet one goes back to the model with what the drawing has instead, as a finding does. The answer carries its `trail` — what was read from the request of its sheet, why each answer after the first was asked for, the requirements checked, where it still departs — and the panel shows it under the proposal, collapsed: "How this was checked — 4 of 5 requirements met · asked 2 times". Nothing of the drawing is added to it.

- **#364, #365 (M26).** The instructions to the model are a core and domain packs — trusses and members, isometric drawing, parts and constraints, buildings, drawing sheets — the core sent with every request and a pack with a request about its domain: by the words of it and of the request it revises and the conversation's, a paper or scale it states, the operations of the documents it follows, and its context's groups and parameters (the service's `packs_for`). Every request of the corpus is given the pack of each operation its recorded answer uses, which the service tests. A request that cannot be done as stated — a sheet and scale too small for it, sizes that contradict each other, a size it depends on and does not give, calculation rather than drafting — is answered with no document and a reply that says what conflicts or is missing; the corpus judges such a case by `asks`, the words its reply must say (`Expected::Asks`), and a drawing that guesses is a miss.

- **0.2.21.** The first nightly evaluation of 0.2.20 fell from about 100% to 69% at l1, 41–45% at l2, and 25% at l5 en: the model had read a size to draw at as a size to dimension, written it as a requirement, and, asked again for it, dimensioned plain circles and rectangles; it had written a plate's holes as a count of outlines, which counted closed polylines only, and drawn a square round each hole to meet it; and it refused requests that only left something open. Now a circle is an outline, a dimension is required only of a request that asks for dimensions (in the instructions, and in the service, which drops any other before checking), and only a request that cannot be drawn stops a drawing: what a request leaves open is chosen.

- **0.2.22.** The nightly evaluation of 0.2.21 recovered l3, l5 en, and l6 and left l1 at 93–95%, l2 at 79–83%, l4 at 78–89%: every first answer was right, and the requirement the model had written of a plain drawing was failed by the check's reading of it — a generator's outline is lines, not a closed polyline; a count is taken on the intent alone, not with what the conversation drew; a layer just made has nothing on it — and the answer asked for again drew for the check: a label on the new layer, a slot as a polyline of short segments, a sheet round a stair, a second "BRACKET" beside the title block's. Requirements are of a sheet: `check_document` checks nothing that is not one, the instructions ask for them of a sheet alone, and say that what an operation draws itself counts.

- **0.2.24 and 0.3.0: the packs and the requirement check measured (#364).** Three arms of the live corpus, each asked once, on the service of 0.2.24, one at a time — three run together met the provider's rate limit and were discarded: as deployed, twice; every pack with every request, the one prompt the instructions were before the packs; and unmet requirements asking nothing again. Passed at the first ask: 98.5% (449 of 456), 98.7% (225 of 228), and 99.1% (226 of 228) — no difference a run's two or three stray misses would not make. A night cost $0.155, $0.161, and $0.157: the instructions are read from the provider's cache, at a tenth of the price, so every pack's 4,600 more tokens a request cost almost nothing. What the packs change is time: an answer's median, every pack against the packs a request is given, went from 5.0 to 3.1 s at l1, 4.4 to 3.0 at l2, 4.8 to 3.2 at l4, 9.2 to 7.2 at l3, and 81 to 73 at l5. The requirement check acts on sheets alone: with it the eight sheets passed 16 of 16 over two runs, without it 7 of 8, which is too few to call a gain and shows no cost — its sheets took 1.7 calls against 2.0. Both stay. Against the nightly nights before 0.2.20 (27–29 October, 641 answers) the nights after 0.2.22 (2–24 November, 4,839) passed 98.0% against 99.1% at the first ask and cost $0.00080 a request against $0.00046: the rise is a floor plan's 1.54 calls where it took 1.02 — of the 16 that took more than one in the deployed arm, 14 were revisions, which the revision check of #358 asks again — and a sheet's longer answers, not the packs, as the arms show. The nightly now asks a miss again and passes a case on any ask (the service's #15); with that, every level is at its target of 100%.

## Revisit when

- A model small enough for the download budget reads intent well: a local adapter would remove the account and the network for AI too.
- The service's retention or the context it needs changes: the privacy statement in §43 and the consent in the panel change with it, by ADR.
- The IR grows past the catalogue — constraints (M21), generators (M22) — which is the plan, and bumps the schema's version each time.
