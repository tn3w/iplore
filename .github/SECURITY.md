# Security policy

## Reporting

Report vulnerabilities privately through
[GitHub security advisories](https://github.com/tn3w/iplore/security/advisories/new).
Do not open public issues for them. Include the version, steps to reproduce and the impact. Expect a
first reply within a week, and a fix or a plan before anything is published. Reporters are named in
the advisory unless they prefer not to be.

## Supported versions

Only the latest release and the current `master` receive fixes.

## Scope

In scope: the readers (Rust, WASM, JavaScript, Python, Go), the builder, the CLI, the web server
integrations, the website with its API and the release workflows, including crashes, hangs or memory
blowups on corrupt databases.

Databases are built from third-party feeds. Wrong, stale or poisoned feed data is a data
quality issue, not a vulnerability: do not rely on an answer as the only security control.

## What you can expect

- Offline lookups send nothing. Only the online client and a download you ask for use the network.
- A corrupt or crafted database gives an error. It cannot run code, crash your program or fill its
  memory.
- The web server integrations block if a rule is wrong, an address is unreadable or
  `iplore-server` is down.

## How iplore is protected

Everything that comes from outside is untrusted:

| From outside | What could go wrong | Protection |
| --- | --- | --- |
| Databases | Crafted files crash the reader or fill the memory | Structure checked when opened, limits on unpacked size. The Rust reader, also behind Python and JavaScript, has no `unsafe` and is fuzzed on every change |
| Visitors' headers | Forged addresses or facts | `X-Forwarded-For` counts only from trusted proxies, forged `X-Iplore-*` headers are removed |
| Requests to the API | Endless input | Limits on the length and number of things asked |
| Downloads | Replaced files | HTTPS, SHA-256 and signed build provenance |
| Feeds | Poisoned lists | HTTPS unless a source has none, limits on size, known addresses are checked before every release |
| Packages and actions | Stolen tokens, changed dependencies | No stored publishing tokens, lock files, actions pinned to a commit |

CodeQL, Semgrep and OpenSSF Scorecard check every change to `master` and run every week. Dependabot
and Scorecard report dependencies with known vulnerabilities.

## Verify a release

```sh
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify <file> -R tn3w/iplore
```

The second command checks that GitHub built the file from this repository. Tags of the Go packages are
signed.

## Known limits

- The `download` calls of the packages and `update` of the integrations rely on HTTPS. They do not
  check SHA-256, so verify the file yourself if you need that.
- `iplore-server` has no login and speaks plain HTTP. Let only your web server reach it.
