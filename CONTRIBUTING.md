# Contributing

Thanks for helping improve Remesh Studio. By contributing you agree that your
contribution is licensed under **GPL-3.0-or-later**, the same license as the
project, and that you have the right to submit it.

## Contributor License Agreement (CLA)

The maintainer keeps the option to offer separate commercial licenses for code
they own. To preserve that option, every non-trivial pull request must include
this line in the PR description:

> I certify that I wrote this contribution (or have the right to submit it) and
> I license it under GPL-3.0-or-later. I grant the maintainer permission to
> relicense my contribution under a different license for commercial offerings.

Small typo fixes need no CLA line.

## Development

```sh
cargo build --offline
cargo test --offline
cargo fmt --check
```

Core rules:

- `src/remesh.rs`, `src/math.rs`, `src/mesh.rs` and other engine modules must stay
  platform-agnostic: no `std::fs`, `std::process`, native dialogs or blocking
  network calls. Importers take bytes + a logical name; exporters return bytes.
- All new source files start with the SPDX GPL-3.0-or-later header used in `src/`.
- New algorithms must be cited in `docs/RESEARCH.md` with a URL and license note.
- Add unit tests for geometry code; keep the palette contrast test passing.
- Run the web build when touching the shell:
  `cargo check --target wasm32-unknown-unknown` and `trunk build --release`.

## Code of conduct

Be respectful and constructive. No harassment, personal attacks or discriminatory
language. Report unacceptable behaviour to the maintainer via a private issue
or the repository's contact channel.
