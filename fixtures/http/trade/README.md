# Trade site responses (synthesized)

GGG's trade API answers this project's build container with HTTP 403, so
these files are **written by hand** in the shape the website's own calls return
(and EE2 reads), not recorded. Replace them with recordings once the live
`check` has run on a PC that can reach the site.

- `search.json`: `POST /api/trade2/search/poe2/{league}`
- `fetch.json`: `GET /api/trade2/fetch/{ids}?query={id}`, one entry `null`
  (a listing gone since the search). Prices are whole amounts, as the site
  takes no fractions (it once had a listing at 0.5 divine, now 2 chaos)
- `error_body.json`: an error object, which the site can send with HTTP 200
- `leagues.json`: `GET /api/trade2/data/leagues`
- `stats.json`: `GET /api/trade2/data/stats`, cut to a few entries

**Recorded** from the live site (2026-12-11), unlike the files above:

- `static.json`: `GET /api/trade2/data/static`, cut to the whole `Currency`
  category and the first two `Fragments` entries
- `fetch_recorded.json`: `GET /api/trade2/fetch/{ids}`, two rare Glass Shanks
  with their properties, mod tiers and sellers' online state. **Anonymised:**
  account and character names, whisper text and stash tab names were replaced
  (`Seller1#0001`, `Character1`, `Tab 1`...); prices, mods and times are as
  recorded.
- `exchange_recorded.json`: `POST /api/trade2/exchange/poe2/{league}`
  (2026-12-12), Chaos Orbs wanted for exalted or divine: the first 12 of 34
  offers. **Anonymised** as above (`Seller1#0001`, `Character1`; result and
  offer ids replaced, whispers shortened); ratios, stock and times are as
  recorded.

The poe.ninja files beside them (`../ninja/`) were recorded from the live API.
