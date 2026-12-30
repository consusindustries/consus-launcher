# Contributing

Consus Launcher is open source so that anyone, especially the security teams of the organizations that run it, can read exactly what it does. If you run it and want it to do something more, you can send the change.

Every change, including ours, is reviewed and merged by a Consus maintainer. That keeps each line answered for by the people who stand behind the launcher in customer security reviews.

## Sending a change

1. **Talk to us first for anything large.** Open an issue or email your Consus contact, so nobody builds something we cannot take.
2. **Fork** this repository and make your change on a branch in your fork.
3. Run **`npm run check`**. It runs the same lint, pin check, and tests as CI.
4. **Open a pull request** against `main`. Leave "Allow edits by maintainers" on, so we can fix small things on your branch instead of asking for another round.
5. CI builds and tests it on macOS and Windows. On your first pull request a maintainer starts that run by hand.
6. A Consus maintainer reviews it. When it is approved and CI is green, a maintainer merges it.

Contributions are licensed under Apache-2.0, the same as the rest of the repository (section 5 of the [LICENSE](LICENSE)).

## What CI checks

- It builds and the tests pass on macOS and Windows, with no Clippy warnings.
- Every dependency is pinned to one exact version (`=1.2.3` in `Cargo.toml`, no `^` or `~` in `package.json`), and `Cargo.lock` matches.
- No new dependency has a known vulnerability, comes from outside crates.io, or uses a license not listed in `src-tauri/deny.toml`.
- The workflows in `.github/` pass a security lint ([zizmor](https://docs.zizmor.sh)).

## What reviewers look at closely

Changes here get the most questions, so say why in the pull request:

- **Network hosts.** The launcher talks to the Consus gateway and portal and nothing else.
- **Dependencies.** Each one is code we ship and answer for; a change that needs none is easier to take.
- **Sign-in, keys, and policy:** `portal.rs`, `signin.rs`, `keychain.rs`, `policy.rs`, and the `policy/` folder.
- **App permissions:** `src-tauri/tauri.conf.json` and `src-tauri/capabilities/`.
- **The workflows** in `.github/`.

Add a test with your change where one fits; the existing tests sit at the bottom of each Rust file. If a person or their IT would notice the change, add a release note in [`changes/`](changes/README.md). Leave the version alone; the release workflow sets it.

## Other ways to help

- **Bugs:** open an issue with your macOS or Windows version, the tool you clicked, and what happened.
- **Security issues:** do not open an issue; see [SECURITY.md](SECURITY.md).
- **Reading and building the code:** see the README's "Build from source" section.

## Releases

Only Consus maintainers release. Installers are built by the release workflow when a change merges, and signed after a maintainer approves the release; see the README's "Releases and SBOM" section.
