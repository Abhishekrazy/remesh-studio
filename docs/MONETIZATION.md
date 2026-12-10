# Monetization & distribution (GPL-3.0-or-later)

Remesh Studio stays open source forever under GPLv3. That does **not** forbid
commercial activity — GPLv3 §4 explicitly allows charging for copies and for
support or warranty ([license text](https://www.gnu.org/licenses/gpl-3.0.txt)).
Sources: [GNU GPL FAQ](https://www.gnu.org/licenses/gpl-faq.html),
[choosealicense](https://choosealicense.com/licenses/gpl-3.0/),
[GitHub Sponsors fees](https://docs.github.com/en/sponsors/sponsoring-open-source-contributors/about-sponsorships-fees-and-taxes).

## Viable revenue streams

1. **Support, consulting, training** — unambiguously permitted by §4. Studios
   pay for workflow integration, bug fixes and SLAs, not for the algorithm.
2. **Sponsorship** — GitHub Sponsors (0% fees for personal accounts), Open
   Collective, Patreon. Blender funds a GPL tool this way
   ([fund](https://fund.blender.org/), [store](https://store.blender.org/)).
3. **Hosted web service** — once the wasm/engine split exists, sell convenience:
   no install, no GPU required, batch queues, team accounts, API access.
   GPLv3 treats mere network interaction as *not* conveying, so server-side
   modifications owe no source to users. **But serving the `.wasm` client is
   conveying** — the web app must show a Corresponding Source link (§6(d)).
4. **Genuinely separate companion products** — DCC plugins or pro utilities
   only if they are separate works at arm's length (fork/exec or simple
   protocol, no shared in-process mesh structs). Our MCP JSON-RPC boundary is a
   suitable candidate. Do not sell a stripped build of the same GPL binary as
   "Pro" — that is still a derivative work.
5. **Dual licensing** — as sole copyright holder we could offer a proprietary
   license for *new* code, but GPL rights already granted cannot be revoked.
   A CLA on external contributions preserves that option; see CONTRIBUTING.md.

## Traps

- AGPLv3 §13 would require source offers to all remote users of a modified
  hosted service. It is **not** chosen here; do not adopt it casually.
- Do not add non-commercial CC-licensed textures/assets to the repository.
- Keep the project name and logo under a separate trademark policy; copyleft
  does not cover trademarks.
- Accept contributions with a CLA so relicensing stays possible.

## Status

Roadmap: ship the GPL core and public repo first; add GitHub Sponsors after the
web demo is live; evaluate a hosted batch service once the wasm core is stable.
