# ADR-0043: cadslate2d.com counts events by name, and nothing about who or what

**Status:** Proposed (2026-12-23)  
**Date:** 2026-12-23  
**Kind:** Governance  
**Design refs:** §8, §43, §46

## Context

DESIGN §43 keeps drawings local and rules out drawing-content telemetry. The published site also sends nothing at all today, and says so. Nobody can therefore tell whether a page people find through a search leads to a drawing, an export, or a subscription, or where they stop.

The maintainer asked for basic counts on 2026-12-23: visits, first drawings, exports, AI sign-ins, and upgrades, never drawing content.

## Decision

1. **An event is a name from a fixed list** (`web/src/app/counted-events.ts`). It carries no value, no identifier, and nothing of the drawing. Each is sent at most once per page load.
2. **What is stored is the name and the time.** `POST /count` is a Cloudflare Pages Function on the site's own origin (`functions/count.ts`). It writes one data point to a Workers Analytics Engine dataset and reads nothing about the sender. There is no cookie and nothing is kept in the browser. Cloudflare keeps the dataset for three months.
3. **A browser that asks not to be tracked is not counted** (Global Privacy Control, or Do Not Track).
4. **Off unless the build says so.** Only `VITE_COUNT_EVENTS=on` counts. CI sets it for the published bundle from the repository variable `COUNT_EVENTS`. A build by anyone else sends nothing, and the end-to-end tests still hold the default build to that.
5. **The pages say so.** In a build that counts, the About box and the flange page say what is counted.

## Alternatives considered

- **A third-party analytics script.** More detail, but another origin in the content-security policy and visitors' data in someone else's hands.
- **Cloudflare's own traffic figures alone.** They show visits and referrers and stay useful beside this. They cannot show a first drawing or an export, which make no request.
- **A visitor identifier.** It would give unique visitors and true funnels, at the cost of the promise the product makes. Page loads are enough to see where people stop.

## Consequences

- Counts are page loads that reached a step, not people. A person who returns is counted again, and bots that run scripts are counted too.
- "Nothing is sent anywhere" is no longer true of the published site, only of drawings. The words that said so change with the build.
- `ai-sign-in` counts sign-in links used, not new accounts, and `upgrade-open` counts Checkout opened, not paid. The AI service and Stripe have those numbers.

## Revisit when

- An event would need a value, or anything that tells one visitor from another: that is a new decision, not a new name.
