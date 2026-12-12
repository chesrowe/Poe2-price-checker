//! Filler mods: ones that rarely add to an item's price, so the search
//! leaves them out by default (searching for them only narrows the
//! listings) and the panel marks them. They don't lower a price either:
//! what they cost an item is the affix slot they take.
//!
//! Kept short on purpose: a mod some builds pay for (accuracy, mana
//! regeneration, flask and charm charges, ailment threshold) isn't here.

/// The stat templates (`stats.ndjson`'s `ref`) counted as filler, with why.
const FILLER: &[(&str, &str)] = &[
    (
        "#% increased Light Radius",
        "Light radius doesn't help in a fight",
    ),
    (
        "#% increased Attribute Requirements",
        "Lower attribute requirements rarely matter",
    ),
    (
        "Gain # Life per enemy killed",
        "Life on kill is too little to matter",
    ),
    (
        "Gain # Mana per enemy killed",
        "Mana on kill is too little to matter",
    ),
    (
        "# to Stun Threshold",
        "Flat stun threshold is small next to the rest",
    ),
    (
        "# to # Physical Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Fire Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Cold Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "# to # Lightning Thorns damage",
        "Thorns matter only to thorns builds",
    ),
    (
        "#% increased Knockback Distance",
        "Knockback rarely helps (and can hurt)",
    ),
    (
        "#% reduced Freeze Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Shock duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Chill Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% reduced Ignite Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% increased Poison Duration on you",
        "Shorter ailments on you rarely matter",
    ),
    (
        "#% increased Duration of Bleeding on You",
        "Shorter ailments on you rarely matter",
    ),
];

/// Why a stat (by its template) is filler, if it is.
pub fn reason(reference: &str) -> Option<&'static str> {
    FILLER
        .iter()
        .find(|(r, _)| *r == reference)
        .map(|(_, why)| *why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filler_template_is_a_stat_ee2_knows() {
        let index = crate::stats::index();
        for (reference, _) in FILLER {
            assert!(
                index.has_reference(reference),
                "{reference:?} isn't in stats.ndjson"
            );
        }
    }

    #[test]
    fn light_radius_is_filler_and_accuracy_is_not() {
        assert!(reason("#% increased Light Radius").is_some());
        assert_eq!(reason("# to Accuracy Rating"), None);
    }
}
