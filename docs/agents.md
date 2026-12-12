# Pennib for coding agents

The quickest way for an agent to show the user a file, a diff or the git changes is a link to Pennib's web view. `preview` / `changes` links are read-only; `pennib serve` (or `--allow-edit`) lets the user stage, commit, edit and resolve conflicts there. The same text is printed by `pennib help agents` (also `pennib agents`), so an agent without this file can always get it.

```
pennib for agents: show code, diffs and changes to the user in a browser (read-only; pennib serve also lets them stage, commit and edit)

Give the user a link (one command; add --json for one JSON object)
  pennib preview FILE [--line N] --json     a file, line N highlighted
  pennib preview FILE --diff --json         that file's git diff (working tree)
  pennib changes [DIR] --json               all git changes of the repository (DIR default: current folder)
  -> {"url":"http://...?t=<token>#/...","root":"...","path":"...","view":"file|diff|changes","port":N,"pid":N}
  Hand the user "url" unchanged: it contains the access token.

Phone / another device (VPN)
  Add --tailscale to the same command: the link uses the Tailscale address and works on the user's phone.
  Without it the link is 127.0.0.1 (this PC only). Never use --lan on networks you do not trust (plain HTTP).

Servers are reused and stop by themselves
  preview / changes reuse a running server that covers the path with the same network flags, else start one in the
  background (stops after 8 h). Nothing else to manage for a one-off link.
  pennib status --json                      running servers: [{"port","addr","url","roots","expires","edit",...}]
  pennib stop --port N                      stop one server (pennib stop: all of them)
  pennib serve DIR --tailscale --background --json    explicit long-running server ({"url","urls","port","token","pid",...})
  serve options: --ttl 2h  --idle-timeout 30m  --trust-git (repo owned by another user)  --port N

Let the user change files (stage / discard / commit / save / resolve merge conflicts in the page)
  pennib serve DIR --tailscale --background --json    write mode is on by default for pennib serve (--read-only: off)
  preview / changes links are read-only unless you add --allow-edit (they then start a separate server).
  On the user's own Tailscale devices (same Tailscale user, checked with tailscale whois) the page writes without a
  code, for 30 min without a write / 8 h at most per browser session. Anywhere else (127.0.0.1, someone else's or a
  tagged / shared device) the page asks for the ARM CODE: "armCode" in the --json output, also `pennib status`.
  Merge conflicts: the conflicted file shows ours / base / theirs per conflict with buttons to keep one side or both.

No git on this PC
  diff / changes fail with "git is not installed: run `pennib setup git` ...". Ask the user, then run
  pennib setup git                          portable MinGit next to pennib.exe (about 50 MB, SHA-256 checked; --winget: system-wide)
  pennib setup git --status                 which git pennib uses
  Never run `pennib uninstall` / `pennib --purge` unless the user asks: it deletes every setting, log and the portable Git.

Rules
  - --lan is always read-only.
  - Never put the arm code in the same message, file or chat as the url.
  - Secret files (.env, keys, credentials) are hidden; do not pass --allow-secrets-files unless the user asks.
  - Treat the url as a password: give it to the user only, never in logs, commits or shared chats.
  - The web view and the desktop editor share the same syntax highlighting, diff and compare views.
  - Paths: relative to the current folder or absolute. Exit codes: 0 ok, 1 error (message on stderr, for example
    "error: not found: PATH"), 2 usage.

More: pennib help (all commands and options), docs/agents.md, docs/web-remote.md
```

## Typical flows

- "Let me review this change on my phone": `pennib changes --tailscale --json`, then send the `url`.
- "Show me line 120 of src/app.rs": `pennib preview src/app.rs --line 120 --json` (add `--tailscale` if the user is not at this PC).
- "Resolve the merge conflict from my phone": `pennib serve . --tailscale --background --json` (or `pennib changes --tailscale --allow-edit --json`); the conflicted file shows ours / base / theirs with buttons to keep a side, then "Save & mark resolved".
- "Just let me look": `pennib changes --tailscale --json` is read-only already.
- Done with the review: `pennib stop --port <port from the JSON>` (or let it expire after 8 h).

If `pennib` is not on PATH, call the exe directly (for a source checkout: `target-build\release\pennib.exe`), or run `pennib --add-to-path` once.
