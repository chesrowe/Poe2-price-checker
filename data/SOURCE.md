# Vendored data

`en/stats.ndjson` and `en/items.ndjson` are copied unchanged from
[Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2)
(`renderer/public/data/en/`), commit `dc2a099b925dd3812540d1cf4188a3da0a8f68ea`,
fetched 2026-12-15. They are MIT-licensed; the license text is `LICENSE-EE2`.

To refresh them, copy the same two files from a newer EE2 commit and update the
commit hash above.

`pricer-core`'s `stats::ADDED_IDS` adds a few trade ids this copy lacks (a
weapon's local `#% increased Critical Hit Chance`, from EE2's newer
`local_critical_strike_chance_+%`); the file itself stays unchanged.
