# The trade site's own lists

**Recorded** from the live site by the app (2026-12-13), whole and unchanged:
what the site offers anyone to search for, with nothing about any player.

- `stats-recorded.json`: `GET /api/trade2/data/stats`, every mod and its id
- `static-recorded.json`: `GET /api/trade2/data/static`, every currency and
  stackable

`scripts/harness_suite.py` gives them to the stand-in trade site, so mods match
as in game on a machine that has never run the app (GitHub's). The cut-down
ones in `../trade/` are for the unit tests. To renew them, copy `stats-*.json`
and `static-*.json` from `%LOCALAPPDATA%\poe2-pricer\cache\trade`, keeping
these names.
