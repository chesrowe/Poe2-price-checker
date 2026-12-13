# Path of Building fixtures

`build.xml` is a **hand-written** Path of Building (PoE2) build file, laid
out as PoB saves one (`Documents\Path of Building (PoE2)\Builds`): a few
`<PlayerStat>`s, gloves, a crossbow and two rings worn in item set 1, a
unique with variants in set 2, and the marks PoB writes on mod lines
(`{enchant}{rune}`, `{desecrated}`, `{range:1}`, `{tags:...}`,
`{variant:2}`). The names are made up. `pricer-core`'s `pob` tests read it,
and `scripts/preview_mock.py` points the scratch config's `pob_build` at it.
