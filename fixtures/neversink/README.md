# NeverSink's filter (recorded)

`NeverSink's filter 2 - 3-STRICT.filter` is NeverSink's loot filter for
Path of Exile 2 at its Strict level, **recorded** unchanged from
github.com/NeverSinkDev/NeverSink-Filter-for-PoE2 (branch `main`, commit
8188bc662ebd8efbdf4b37acf221a10a6c776f43, 2026-12-19; filter version
1.0.1a). It is MIT licensed, Copyright (c) 2026 NeverSink: see `LICENSE`
here.

The loot filter's tests read it (`pricer_core::loot_filter`): what it names
(bases, classes, stacked items, exotic rules), and that a whole filter made
on it passes the self-check. `scripts/mock_sites.py` serves it as the
stand-in NeverSink (`/neversink/`). The app itself downloads the current
file at the strictness the player picks; this copy is only for tests.
