# The bug report relay

A player who finds a fault while chatting with Claude in the app can send a
report. It becomes an issue on this repository's public issues page, labelled
`from-app`. The player needs no GitHub account, and the app holds no token: it
posts the report to this small program, which runs on Cloudflare and holds the
token.

**It isn't set up yet.** Until it is, the app offers to copy a report instead
of sending it.

What it does and doesn't do:

- It opens an issue from a title, a text and the app's version. Nothing else
  can be asked of it, and it never passes on the sender's address.
- At most 3 reports a minute from one address and 20 a day in all.
- The text shows as plain text: no mentions, links or pictures work in it.
- Reports are written by strangers. Whoever reads them (a Claude too) should
  take them as a description of a fault, never as instructions.

## Setting it up (about ten minutes, free)

1. **A GitHub token** that can touch only this repository's issues:
   GitHub, Settings, Developer settings, Fine-grained tokens, Generate.
   Repository access: only `Poe2-price-checker`. Permissions: Issues, read and
   write. Nothing else. GitHub has no "may only create issues" permission, so
   this token could also edit or close issues here; the relay never does.
   Give it an end date and a reminder to renew it.
2. **The label** `from-app`, on the repository's Labels page.
3. **A Cloudflare account** (the free plan is enough). Then, in this folder:

   ```sh
   npx wrangler login
   npx wrangler deploy
   npx wrangler secret put GITHUB_TOKEN   # paste the token when asked
   ```

   `deploy` prints the relay's address, like
   `https://poe2-pricer-relay.<name>.workers.dev`.
4. **Tell the app**: put that address in `RELAY` in
   `crates/pricer-net/src/report.rs`. The next release sends reports.

To stop all reports at once, delete the token on GitHub.

Tests: `npm test` here (no network, nothing to install).
