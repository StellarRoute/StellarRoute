# PolinRider security scan

StellarRoute runs a read-only malware-indicator scan on every pull request,
on every push to `main`, and on demand. It looks for signs of the
PolinRider / "Contagious Interview" supply-chain campaign, which hides
malicious code in contributor repositories, plus common credential-theft and
obfuscation patterns.

- Workflow: `.github/workflows/polinrider-security.yml`
- Scanner: `scripts/security/scan-polinrider.sh`
- Status check: **PolinRider Security Scan**

## What it checks

1. Published PolinRider code markers, in text and binary files.
2. VS Code `.vscode/tasks.json` tasks that auto-run on folder open,
   especially ones that run `node` on a font or image file.
3. The campaign's `.gitignore` fingerprint and helper batch files.
4. Font files (`.woff`, `.woff2`, `.ttf`, `.otf`, `.eot`) that are really text
   or JavaScript.
5. Known malware drop paths such as `dist/setup.js`.
6. npm `install` / `prepare` / `publish` scripts that download or execute code,
   in every `package.json`.
7. Build configs (`*.config.js`, `*.config.ts`, …) with a line over 2,000
   characters, the "appended payload" variant.
8. Rust `build.rs` scripts that run a shell or downloader at build time.
9. Decoded-`eval` and hex-identifier obfuscation, private keys, SSH/AWS
   credential paths, hardcoded tokens, known exfiltration endpoints,
   `curl | sh` in application code, and tracked `.env` files.

On pull requests it also fails closed on high-risk paths (`.vscode/tasks.json`,
`dist/setup.js`, `.env`) and warns when a PR changes CI workflows or the scanner
itself.

## How it stays safe

- It only reads files (`grep`, `file`, JSON parsing). Nothing it scans is
  executed, and it installs nothing and uses no secrets or network access.
- The workflow has `contents: read` only and pins `actions/checkout` by SHA.
- On pull requests the scanner script is taken from the **base branch**, so a
  PR cannot weaken the rules it is checked against.
- The repository contains no malware samples. Indicator strings are stored
  in split fragments, and the self-test writes its inert samples to a
  temporary directory at run time and deletes them afterwards.

## Results

| Exit code | Meaning |
| --- | --- |
| 0 | Clean. Warnings, if any, need a human look but are not proof of malware. |
| 1 | Confirmed indicators. Do not merge; review the findings. |
| 2 | Usage or setup error. |

Known warnings on `main` that are legitimate: the rustup installer line in
`scripts/setup.sh`, and the staging server IP in `sdk-js/examples/embed-quote.ts`.

## Run it locally

```bash
bash scripts/security/scan-polinrider.sh . repo       # full scan
bash scripts/security/scan-polinrider.sh . self-test  # prove the rules work
```

## Changing the scanner

Changes to `scripts/security/`, this document or the workflow need maintainer
review. Do not remove or loosen a rule to make a scan pass; fix the flagged
file instead.
