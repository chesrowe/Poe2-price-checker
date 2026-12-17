# Path of Building fixtures

`build.xml` is a **hand-written** Path of Building (PoE2) build file, laid
out as PoB saves one (`Documents\Path of Building (PoE2)\Builds`): a few
`<PlayerStat>`s, gloves, a crossbow and two rings worn in item set 1, a
unique with variants in set 2, and the marks PoB writes on mod lines
(`{enchant}{rune}`, `{desecrated}`, `{range:1}`, `{tags:...}`,
`{variant:2}`), and two skills, Fragmentation Rounds (the main one) and
High Velocity Rounds, each in a socket group of its own (for the panel's
skill dropdown). The names are made up. `pricer-core`'s `pob` tests read it,
and `scripts/preview_mock.py` points the scratch config's `pob_build` at it.

`character.json` is a **hand-written** answer of GGG's account API
(`/character/poe2/<name>`), as Path of Building's Import tab reads it: a
level 91 character wearing one rare ring, no skills, an empty tree. The
build container can't reach GGG, and a real answer would hold an account's
character. `pob_calc`'s ignored `the_installed_pob_imports_a_character`
test imports it into `build.xml` with the installed PoB, and the ignored
`a_copy_of_pobs_source_makes_a_characters_first_build` makes a new build
from it with a copy of PoB's source. Its `passives` has an empty
`quest_stats`, which PoB 0.26's tree import reads.

`manifest-0.26.0.xml` is **recorded**: Path of Building (PoE2)'s own
`manifest.xml` at its release tag `v0.26.0`, from
raw.githubusercontent.com (the file list, parts and SHA-1s PoB's updater
works from). `pricer-core`'s `pob_copy` tests read it.
