//! What the optimizer advises, held against the game's own rules rather
//! than against Path of Building's number for the finished plan: PoB keeps
//! counting things the game would switch off, so both numbers can agree
//! and the player still lose what they were promised (the audit of
//! 2026-12-26). Each test follows the advice as a player would and asks
//! whether the game would allow the result.
//!
//! All need a clone of PoB's source (`POE2_PRICER_POB_DIR`):
//! `cargo build -p pricer-app`, then `--ignored`.

use super::*;
use pricer_core::optimize::{OptimizeInfo, OptimizeRequest};
use pricer_core::pob::{Change, NewItem};
use std::collections::{BTreeMap, BTreeSet};

/// A build to try advice on, its folder kept for as long as it is used.
pub(super) struct Player {
    calc: Calc,
    _cache: tempfile::TempDir,
}

impl Player {
    /// The fixture, its attribute needs met by far, as `edit` changes its
    /// text (its class, its level).
    pub(super) fn new(edit: impl Fn(String) -> String) -> Player {
        let dir = std::env::var("POE2_PRICER_POB_DIR")
            .expect("POE2_PRICER_POB_DIR: a clone of PathOfBuilding-PoE2");
        let pob = find(&dir).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pob/build.xml");
        let line = "+29 to Strength\n";
        let xml = std::fs::read_to_string(fixture).unwrap().replacen(
            line,
            &format!("{line}+400 to all Attributes\n"),
            1,
        );
        let build = cache.path().join("build.xml");
        std::fs::write(&build, edit(xml)).unwrap();
        let calc_dir = cache.path().join("pob-calc");
        std::fs::create_dir_all(&calc_dir).unwrap();
        std::fs::write(
            crate::game_data::anoints_file(&calc_dir),
            recipes(&dir).to_string(),
        )
        .unwrap();
        let mut calc = Calc::start(&pob, &calc_dir).unwrap();
        calc.load(&build).unwrap();
        Player {
            calc,
            _cache: cache,
        }
    }

    pub(super) fn does(&mut self, change: &Change) {
        self.calc
            .edit(change, None)
            .unwrap_or_else(|e| panic!("{change:?}: {e:#}"));
    }

    pub(super) fn wears(&mut self, slot: &str, item: &str) {
        self.does(&Change::AddItem {
            item: NewItem::Text { item: item.into() },
            wear: true,
            slot: Some(slot.into()),
            active: false,
        });
    }

    /// A skill in a group of its own, with these supports.
    pub(super) fn uses(&mut self, skill: &str, supports: &[&str]) -> pricer_core::pob::SkillAt {
        let add = |group, name: &str| Change::AddGem {
            group,
            name: name.into(),
            replace: None,
        };
        self.does(&add(0, skill));
        let group = self.groups();
        for s in supports {
            self.does(&add(group, s));
        }
        pricer_core::pob::SkillAt { group, active: 1 }
    }

    fn groups(&mut self) -> u32 {
        self.calc
            .build
            .as_ref()
            .unwrap()
            .skills
            .iter()
            .map(|s| s.at.group)
            .max()
            .unwrap()
    }

    pub(super) fn takes(&mut self, passive: &str) -> u32 {
        let node = self
            .calc
            .tree()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.name == passive)
            .unwrap_or_else(|| panic!("no passive {passive}"))
            .id;
        self.does(&Change::Alloc {
            node,
            attribute: None,
            weapon_set: None,
        });
        node
    }

    pub(super) fn number(&mut self, name: &str) -> f64 {
        let (_, v) = self.calc.output(&[name.to_owned()], false, None).unwrap();
        v.get(name).and_then(Value::as_f64).unwrap_or(0.0)
    }

    /// PoB's figure for a skill's damage now, by the skill's name; none if
    /// the build no longer has it.
    fn dps(&mut self, skill: &str) -> Option<f64> {
        let at = self.calc.build.as_ref().unwrap().skill_named(skill)?;
        self.calc.output(&[], false, Some(at)).unwrap().0.dps
    }

    fn advice(
        &mut self,
        req: &OptimizeRequest,
        main: Option<pricer_core::pob::SkillAt>,
    ) -> OptimizeInfo {
        let advice = self.calc.optimize(req, main, &mut |_| {}).unwrap();
        say(&advice);
        assert!(
            !advice.moves.is_empty(),
            "nothing advised: this proves nothing"
        );
        advice
    }

    /// What a search advises when it may rightly find nothing.
    fn advice_or_none(
        &mut self,
        req: &OptimizeRequest,
        main: Option<pricer_core::pob::SkillAt>,
    ) -> OptimizeInfo {
        let advice = self.calc.optimize(req, main, &mut |_| {}).unwrap();
        say(&advice);
        advice
    }

    /// The points the tree costs: its shared passives, and the most any
    /// one weapon set has.
    fn points(&mut self) -> usize {
        let tree = self.calc.tree().unwrap();
        let now = self.calc.tree_alloc(None).unwrap();
        let (mut shared, mut sets) = (0, [0; 4]);
        for id in &now.alloc {
            let node = tree.nodes.iter().find(|n| n.id == *id).unwrap();
            if node.asc == Some(true) || node.kind.ends_with("Start") {
                continue;
            }
            match now.weapon_sets.get(&id.to_string()) {
                Some(set) => sets[usize::from(*set)] += 1,
                None => shared += 1,
            }
        }
        println!("{shared} shared, by weapon set {sets:?}: {:?}", now.points);
        shared + sets.iter().max().unwrap()
    }

    fn follows(&mut self, advice: &OptimizeInfo) {
        for c in advice.changes() {
            self.does(&c);
        }
    }
}

/// A search of nothing yet: each test says what it is of. Only `slots`
/// may take another item.
fn ask(slots: &[&str]) -> OptimizeRequest {
    const ALL: [&str; 19] = [
        "Weapon 1",
        "Weapon 2",
        "Weapon 1 Swap",
        "Weapon 2 Swap",
        "Helmet",
        "Body Armour",
        "Gloves",
        "Boots",
        "Amulet",
        "Ring 1",
        "Ring 2",
        "Ring 3",
        "Belt",
        "Charm 1",
        "Charm 2",
        "Charm 3",
        "Flask 1",
        "Flask 2",
        "Jewels",
    ];
    OptimizeRequest {
        goal: "damage".into(),
        gems: false,
        items: !slots.is_empty(),
        anoints: false,
        jewels: false,
        socketables: false,
        flasks: false,
        rares: false,
        passives: false,
        points: 0,
        respec: 0,
        keep: 0.0,
        keep_resists: false,
        keep_speed: false,
        keep_mana: false,
        keep_stuns: false,
        skip_slots: ALL
            .iter()
            .filter(|s| !slots.contains(*s))
            .map(|s| (*s).to_owned())
            .collect(),
        slot_kinds: BTreeMap::new(),
        ..OptimizeRequest::default()
    }
}

/// A recipe for every passive of PoB's tree, as the game's files give the
/// app (only notables are offered).
fn recipes(pob: &str) -> Value {
    let tree = Path::new(pob).join("src/TreeData/1_0/tree.lua");
    let recipes: serde_json::Map<String, Value> = std::fs::read_to_string(tree)
        .unwrap()
        .split("stringId=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(id, _)| (id.to_owned(), json!(["Ire", "Guilt", "Greed"])))
        .collect();
    recipes.into()
}

/// The fixture as another class, with a tree: `ids` are PoB's class and
/// ascendancy numbers, `spec` the rest of its `<Spec>` element.
pub(super) fn of_class(xml: &str, name: [&str; 3], ids: [u8; 2], spec: &str) -> String {
    let [class, ascendancy, internal] = name;
    let [id, ascend] = ids;
    let tree = format!(
        "<Tree activeSpec=\"1\"><Spec treeVersion=\"1_0\" classId=\"{id}\" \
         classInternalId=\"{id}\" ascendClassId=\"{ascend}\" ascendancyInternalId=\"{internal}\" \
         secondaryAscendClassId=\"nil\" masteryEffects=\"\" {spec}</Spec></Tree><Items "
    );
    xml.replace(
        "className=\"Mercenary\" ascendClassName=\"Witchhunter\"",
        &format!("className=\"{class}\" ascendClassName=\"{ascendancy}\""),
    )
    .replacen("<Items ", &tree, 1)
}

fn say(advice: &OptimizeInfo) {
    let dps = |n: &Option<pricer_core::optimize::Numbers>| n.as_ref().and_then(|n| n.dps);
    println!("dps {:?} -> {:?}", dps(&advice.before), dps(&advice.after));
    for m in &advice.moves {
        println!("  {:<8} {:<60} {:>8}", m.kind, m.text, m.gain);
    }
    println!("  notes {:?}", advice.notes);
}

fn close(said: f64, made: f64) -> bool {
    (said - made).abs() <= 1e-3 * said.abs()
}

fn spirit_amulet(spirit: f64) -> String {
    format!("Rarity: RARE\nSpirit Choker\nStellar Amulet\nImplicits: 0\n+{spirit} to Spirit\n")
}

/// "Recover 50% of maximum Life when you Heavy Stun a Rare or Unique
/// Enemy": PoB has nothing for it.
const UNREAD: &str = "Flip the Script";

const GRANTS_FIREBOLT: &str = "Rarity: RARE\nTest Pyre\nAshen Staff\nItem Level: 80\n\
    Implicits: 1\nGrants Skill: Level 15 Firebolt\n+30 to maximum Life\n";

/// Spirit is what persistent skills reserve; one there isn't Spirit for is
/// off in the game, where PoB only shows the Spirit left as negative and
/// counts the skill all the same. No guard of the search looks at it.
#[test]
#[ignore]
fn an_item_swap_leaves_the_spirit_the_skills_reserve() {
    let mut p = Player::new(|x| x);
    p.wears("Amulet", &spirit_amulet(90.0));
    p.uses("Herald of Ash", &[]);
    p.uses("Berserk", &[]);
    assert!(p.number("SpiritUnreserved") >= 0.0);
    let advice = p.advice(&ask(&["Amulet", "Ring 2"]), None);
    p.follows(&advice);
    let left = p.number("SpiritUnreserved");
    assert!(left >= 0.0, "{left} Spirit left: a skill is off");
}

/// The same with passives refunded ("20% increased Reservation Efficiency
/// of Herald Skills").
#[test]
#[ignore]
fn a_refund_leaves_the_spirit_the_skills_reserve() {
    let mut p = Player::new(|x| x);
    p.takes("Fate Finding");
    p.uses("Herald of Ash", &[]);
    p.uses("Herald of Thunder", &[]);
    let short = -p.number("SpiritUnreserved");
    p.wears("Amulet", &spirit_amulet(short));
    assert!(p.number("SpiritUnreserved") >= 0.0);
    let req = OptimizeRequest {
        passives: true,
        deep_passives: false,
        // A point to spend as well: with nothing to refund there would be
        // no advice, which proves nothing.
        points: 1,
        respec: 12,
        ..ask(&[])
    };
    let advice = p.advice(&req, None);
    p.follows(&advice);
    let left = p.number("SpiritUnreserved");
    assert!(left >= 0.0, "{left} Spirit left: a skill is off");
}

/// The same with a support that makes the skill cost more Spirit (Hulking
/// Minions: "cost significantly more Spirit to maintain").
#[test]
#[ignore]
fn a_support_leaves_the_spirit_its_skill_reserves() {
    let mut p = Player::new(|x| x);
    let at = p.uses(
        "Skeletal Reaver",
        &[
            "Meat Shield I",
            "Minion Pact I",
            "Loyalty",
            "Last Gasp",
            "Magnified Area I",
        ],
    );
    let short = -p.number("SpiritUnreserved");
    p.wears("Amulet", &spirit_amulet(short));
    assert!(p.number("SpiritUnreserved") >= 0.0);
    let req = OptimizeRequest {
        gems: true,
        ..ask(&[])
    };
    let advice = p.advice(&req, Some(at));
    p.follows(&advice);
    let left = p.number("SpiritUnreserved");
    assert!(left >= 0.0, "{left} Spirit left: the minion is gone");
}

/// The main skill is the worn staff's own ("Grants Skill: Level 15
/// Firebolt"): without the staff there is no such skill.
#[test]
#[ignore]
fn the_item_that_grants_the_main_skill_stays() {
    let mut p = Player::new(|x| x);
    p.wears("Weapon 1", GRANTS_FIREBOLT);
    let at = p.calc.build.as_ref().unwrap().skill_named("Firebolt");
    assert!(at.is_some());
    let advice = p
        .calc
        .optimize(&ask(&["Weapon 1"]), at, &mut |_| {})
        .unwrap();
    say(&advice);
    let said = advice.after.as_ref().unwrap().dps.unwrap();
    p.follows(&advice);
    let made = p.dps("Firebolt");
    assert!(
        made.is_some_and(|m| close(said, m)),
        "said {said}, made {made:?} (none: the skill went with the staff)"
    );
}

/// An aura the worn item grants (a Stoic Sceptre's Discipline) goes with
/// the item, energy shield and all.
#[test]
#[ignore]
fn an_aura_goes_with_the_item_that_grants_it() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Weapon 1",
        "Rarity: RARE\nTest Rod\nAttuned Wand\nItem Level: 80\nImplicits: 0\n+30 to maximum Life\n",
    );
    p.wears(
        "Weapon 2",
        "Rarity: RARE\nTest Mace\nStoic Sceptre\nItem Level: 80\nSpirit: 100\nImplicits: 1\n\
         Grants Skill: Level 18 Discipline\n+30 to maximum Life\n",
    );
    let at = p.uses("Spark", &[]);
    let advice = p.advice(&ask(&["Weapon 2"]), Some(at));
    let said = advice.after.as_ref().unwrap().energy_shield.unwrap();
    p.follows(&advice);
    let made = p.number("EnergyShield");
    assert!(close(said, made), "energy shield: said {said}, made {made}");
}

/// A two-handed weapon leaves no hand for the shield: what the shield gave
/// can't be counted beside it.
#[test]
#[ignore]
fn a_shield_isnt_counted_beside_a_new_two_hander() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Weapon 1",
        "Rarity: RARE\nTest Club\nWooden Club\nItem Level: 80\nImplicits: 0\n+30 to maximum Life\n",
    );
    p.wears(
        "Weapon 2",
        "Rarity: RARE\nTest Ward\nSplintered Tower Shield\nImplicits: 0\n+400 to maximum Life\n",
    );
    let at = p.uses("Boneshatter", &[]);
    let mut req = ask(&["Weapon 1", "Ring 2", "Amulet"]);
    req.slot_kinds.insert("Weapon 1".into(), vec!["any".into()]);
    let advice = p.advice(&req, Some(at));
    let said = advice.after.as_ref().unwrap().life.unwrap();
    p.follows(&advice);
    // (With the skill searched for, as the advice's numbers are.)
    let made = p.calc.output(&["Life".into()], false, Some(at)).unwrap().1;
    let made = made["Life"].as_f64().unwrap();
    assert!(close(said, made), "life: said {said}, made {made}");
}

/// Waistgate: "Life and Mana Flasks can be equipped in either slot". A life
/// flask in the mana flask's slot comes off with the belt.
#[test]
#[ignore]
fn a_flask_only_the_belt_allows_isnt_counted_without_it() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Belt",
        "Rarity: UNIQUE\nWaistgate\nHeavy Belt\nItem Level: 80\nImplicits: 1\n\
         Has 1 Charm Slot\n+50 to maximum Life\n\
         Life and Mana Flasks can be equipped in either slot\n",
    );
    p.does(&Change::AddItem {
        item: NewItem::Text {
            item: "Rarity: MAGIC\nUltimate Life Flask\nItem Level: 80\nImplicits: 0\n\
                   20% increased Damage\n"
                .into(),
        },
        wear: true,
        slot: Some("Flask 2".into()),
        active: true,
    });
    let advice = p.advice(&ask(&["Belt", "Ring 2"]), None);
    let said = advice.after.as_ref().unwrap().dps.unwrap();
    p.follows(&advice);
    let made = p.calc.output(&[], false, None).unwrap().0.dps.unwrap();
    let before = advice.before.as_ref().unwrap().dps.unwrap();
    assert!(
        close(said, made),
        "said {said}, made {made} (from {before})"
    );
}

/// The Bringer of Rain: "You can wield Two-Handed Axes, Maces and Swords in
/// one hand". Without it (nor Giant's Blood) the second one drops.
#[test]
#[ignore]
fn the_helmet_that_lets_two_two_handers_be_held_stays() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Helmet",
        "Rarity: UNIQUE\nThe Bringer of Rain\nDecorated Helm\nItem Level: 80\nImplicits: 0\n\
         Can't use Body Armour\n\
         You can wield Two-Handed Axes, Maces and Swords in one hand\n",
    );
    let sword =
        "Rarity: RARE\nTest Edge\nCorroded Longsword\nImplicits: 0\n+200 to all Attributes\n";
    p.wears("Weapon 1", sword);
    p.wears("Weapon 2", sword);
    p.uses("Rapid Assault", &[]);
    let advice = p
        .calc
        .optimize(&ask(&["Helmet"]), None, &mut |_| {})
        .unwrap();
    say(&advice);
    let off = advice.moves.iter().find(|m| m.text.ends_with("in Helmet"));
    assert!(
        off.is_none(),
        "takes the helmet off: {:?}",
        off.map(|m| &m.text)
    );
}

/// Smith's Masterwork: "Can only use a Normal Body Armour".
#[test]
#[ignore]
fn a_smith_of_kitava_with_masterwork_is_offered_no_unique_body_armour() {
    let mut p = Player::new(|x| {
        let name = ["Warrior", "Smith of Kitava", "Warrior3"];
        of_class(&x, name, [6, 3], "nodes=\"\">")
    });
    p.takes("Smith's Masterwork");
    p.wears("Body Armour", "Rarity: NORMAL\nRusted Cuirass\n");
    let rares = OptimizeRequest {
        goal: "defence".into(),
        items: false,
        rares: true,
        rares_from: pricer_core::optimize::RareSource::Craft,
        ..ask(&["Body Armour"])
    };
    let mut offered = Vec::new();
    for req in [ask(&["Body Armour"]), rares] {
        let advice = p.calc.optimize(&req, None, &mut |_| {}).unwrap();
        say(&advice);
        offered.extend(advice.moves.into_iter().map(|m| m.text));
    }
    assert!(offered.is_empty(), "can't be worn: {offered:?}");
}

/// Controlled Metamorphosis: "Passives in Radius can be Allocated without
/// being connected to your tree". Another jewel in its socket unallocates
/// them, which the advice has to count or say.
#[test]
#[ignore]
fn a_jewel_that_holds_passives_isnt_swapped_out_unsaid() {
    let mut p = Player::new(|x| x);
    let tree = p.calc.tree().unwrap();
    let alloc = |node| Change::Alloc {
        node,
        attribute: None,
        weapon_set: None,
    };
    let start = tree.nodes.iter().find(|n| n.start == Some(true)).unwrap();
    let mut sockets: Vec<_> = tree.nodes.iter().filter(|n| n.kind == "Socket").collect();
    sockets.sort_by(|a, b| {
        let far = |n: &pricer_core::pob_tree::TreeNode| (n.x - start.x).hypot(n.y - start.y);
        far(a).total_cmp(&far(b))
    });
    let socket = sockets
        .into_iter()
        .find(|s| p.calc.edit(&alloc(s.id), None).is_ok())
        .unwrap();
    p.wears(
        &format!("Jewel {}", socket.id),
        "Rarity: UNIQUE\nControlled Metamorphosis\nDiamond\nItem Level: 80\nLimited to: 1\n\
         Radius: Variable\nImplicits: 0\nOnly affects Passives in Medium Ring\n\
         Passives in Radius can be Allocated without being connected to your tree\n\
         -5% to all Elemental Resistances\n",
    );
    let now = p.calc.tree_alloc(None).unwrap();
    let ring = now.sockets[&socket.id].ring.unwrap();
    for n in tree.nodes.iter().filter(|n| n.kind == "Notable") {
        let d = (n.x - socket.x).hypot(n.y - socket.y);
        if d > ring[0] && d < ring[1] && !now.alloc.contains(&n.id) {
            println!("in the ring: {} {:?}", n.name, n.stats);
            p.does(&alloc(n.id));
        }
    }
    let had = p.points();
    let req = OptimizeRequest {
        jewels: true,
        goal: "defence".into(),
        ..ask(&["Jewels"])
    };
    let advice = p.advice_or_none(&req, None);
    p.follows(&advice);
    let left = p.points();
    assert_eq!(left, had, "passives lost that the advice says nothing of");
    assert!(
        advice.notes.iter().any(|n| n.contains("joined through it")),
        "says why the jewel stays: {:?}",
        advice.notes
    );
}

/// A Master at Arms's third weapon set shares its points as the other two
/// do (PoB's Build.lua counts the most any of the three has): refunding set
/// 1's passives frees nothing while set 3 has as many.
#[test]
#[ignore]
fn a_refund_frees_no_point_while_the_third_weapon_set_has_as_many() {
    let master = |spec: &str| {
        let spec = spec.to_owned();
        let name = ["Duelist", "Master at Arms", "Duelist1"];
        move |x: String| of_class(&x, name, [3, 1], &spec)
    };
    // Manifold Mastery and the way to it.
    const OWN: &str = "50986,62386,34463,50042";
    let mut p = Player::new(master(&format!("nodes=\"{OWN}\">")));
    let tree = p.calc.tree().unwrap();
    let mut node = |name: &str, set| {
        let node = tree.nodes.iter().find(|n| n.name == name).unwrap().id;
        p.does(&Change::Alloc {
            node,
            attribute: None,
            weapon_set: Some(set),
        });
        node
    };
    let keep = node("Relentless", 1);
    node("Untouchable", 2);
    // The app can't allocate to a third set, but an imported build has it:
    // the same passives as sets 3 and 1.
    let sets = p.calc.tree_alloc(None).unwrap().weapon_sets;
    let of = |set: u8| {
        let ids = sets.iter().filter(|(_, s)| **s == set);
        ids.map(|(id, _)| id.as_str()).collect::<Vec<_>>().join(",")
    };
    let (one, three) = (of(2), of(1));
    let mut p = Player::new(master(&format!(
        "nodes=\"{OWN},{one},{three}\"><WeaponSet1 nodes=\"{one}\"/><WeaponSet3 nodes=\"{three}\"/>"
    )));
    p.wears(
        "Weapon 1",
        "Rarity: RARE\nTest Club\nWooden Club\nItem Level: 80\nImplicits: 0\n+30 to maximum Life\n",
    );
    let at = p.uses("Boneshatter", &[]);
    let had = p.points();
    let req = OptimizeRequest {
        passives: true,
        deep_passives: false,
        points: 0,
        respec: 5,
        always: vec![keep],
        ..ask(&[])
    };
    let advice = p.advice_or_none(&req, Some(at));
    p.follows(&advice);
    let now = p.points();
    assert!(now <= had, "{now} points spent, of the {had} there are");
}

/// Changing an item that grants a skill renumbers the skill groups after
/// it, and the supports' edits name their group by number: they are
/// refused, or go to another skill.
#[test]
#[ignore]
fn supports_go_to_their_skill_after_an_item_that_grants_one_is_replaced() {
    let mut p = Player::new(|x| x);
    p.wears("Weapon 1", GRANTS_FIREBOLT);
    let at = p.uses("Arc", &["Loyalty", "Magnified Area I", "Chain I"]);
    let req = OptimizeRequest {
        gems: true,
        ..ask(&["Weapon 1"])
    };
    let advice = p.advice(&req, Some(at));
    let said = advice.after.as_ref().unwrap().dps.unwrap();
    let mut refused = Vec::new();
    for c in advice.changes() {
        if let Err(e) = p.calc.edit(&c, None) {
            let what = format!("{c:?}").chars().take(90).collect::<String>();
            refused.push(format!("{what}: {e:#}"));
        }
    }
    let made = p.dps("Arc");
    assert!(
        refused.is_empty() && made.is_some_and(|m| close(said, m)),
        "said {said}, made {made:?}, refused {refused:#?}"
    );
}

/// Solus Ipse: "You can Socket 2 additional copies of each Lineage Support
/// Gem, in different Skills". Without it, only one of two copies works.
#[test]
#[ignore]
fn the_helmet_that_allows_a_second_lineage_support_stays() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Helmet",
        "Rarity: UNIQUE\nSolus Ipse\nGrand Visage\nItem Level: 80\nImplicits: 0\n\
         +60 to maximum Mana\n\
         You can Socket 2 additional copies of each Lineage Support Gem, in different Skills\n",
    );
    p.uses("Arc", &["Uhtred's Augury"]);
    let at = p.uses("Spark", &["Uhtred's Augury"]);
    let advice = p
        .calc
        .optimize(&ask(&["Helmet"]), Some(at), &mut |_| {})
        .unwrap();
    say(&advice);
    let off = advice.moves.iter().find(|m| m.text.ends_with("in Helmet"));
    assert!(
        off.is_none(),
        "takes the helmet off: {:?}",
        off.map(|m| &m.text)
    );
}

/// The game instils no corrupted amulet: its anoint is what it is.
#[test]
#[ignore]
fn a_corrupted_amulet_isnt_anointed() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Amulet",
        "Rarity: RARE\nDoom Charm\nCrimson Amulet\n--------\nItem Level: 80\n--------\n\
         +50 to maximum Life\n--------\nCorrupted\n",
    );
    let req = OptimizeRequest {
        items: false,
        anoints: true,
        ..ask(&["Amulet"])
    };
    let advice = p.calc.optimize(&req, None, &mut |_| {}).unwrap();
    say(&advice);
    let told: Vec<_> = advice.moves.iter().map(|m| &m.text).collect();
    assert!(told.is_empty(), "{told:?}");
}

/// A passive with a line PoB can't read is worth nothing by its numbers, so
/// it was the first to go for the points: it's the player's to refund.
#[test]
#[ignore]
fn a_passive_the_app_cant_count_isnt_refunded() {
    let mut p = Player::new(|x| x);
    let tree = p.calc.tree().unwrap();
    // One whose every line is unread, so that nothing speaks for it.
    let name = UNREAD;
    let node = p.takes(name);
    println!(
        "{:?}",
        tree.nodes.iter().find(|n| n.id == node).unwrap().stats
    );
    let req = OptimizeRequest {
        passives: true,
        points: 0,
        respec: 5,
        ..ask(&[])
    };
    for deep_passives in [false, true] {
        let req = OptimizeRequest {
            deep_passives,
            seconds: 25,
            ..req.clone()
        };
        let advice = p.advice_or_none(&req, None);
        assert!(
            advice.tree_alloc.is_empty() || advice.tree_alloc.contains(&node),
            "refunds {name}"
        );
        assert!(
            advice.notes.iter().any(|n| n.contains(name)),
            "{:?}",
            advice.notes
        );
    }
}

/// Being read isn't being counted: now that the app reads Necrosectomy's
/// line (2026-12-26), a search by one of PoB's own numbers, which have no
/// Impale, would refund it for giving nothing, where being unread had kept
/// it. Only a goal the skill rotation scores can judge it.
#[test]
#[ignore]
fn a_passive_only_the_rotation_can_count_isnt_refunded_for_pobs_numbers() {
    let mut p = Player::new(|x| x);
    let name = "Necrosectomy";
    let node = p.takes(name);
    let req = OptimizeRequest {
        passives: true,
        points: 0,
        respec: 5,
        ..ask(&[])
    };
    for deep_passives in [false, true] {
        let req = OptimizeRequest {
            deep_passives,
            seconds: 25,
            ..req.clone()
        };
        let advice = p.advice_or_none(&req, None);
        assert!(
            advice.tree_alloc.is_empty() || advice.tree_alloc.contains(&node),
            "refunds {name}"
        );
        assert!(
            advice.notes.iter().any(|n| n.contains(name)),
            "{:?}",
            advice.notes
        );
    }
}

/// With only set 1's skill searched for, set 2's own passives do nothing for
/// it, but plenty for the skill used in set 2.
#[test]
#[ignore]
fn the_other_weapon_sets_passives_arent_refunded() {
    let mut p = Player::new(|x| x);
    let before = p.calc.tree_alloc(None).unwrap().alloc;
    let tree = p.calc.tree().unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|n| n.name == "Fate Finding")
        .unwrap()
        .id;
    p.does(&Change::Alloc {
        node,
        attribute: None,
        weapon_set: Some(2),
    });
    let mine: Vec<u32> = p
        .calc
        .tree_alloc(None)
        .unwrap()
        .alloc
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    let req = OptimizeRequest {
        passives: true,
        deep_passives: false,
        points: 0,
        respec: 12,
        goal: "defence".into(),
        ..ask(&[])
    };
    let advice = p.advice_or_none(&req, None);
    for id in mine {
        assert!(
            advice.tree_alloc.is_empty() || advice.tree_alloc.contains(&id),
            "refunds {id}, of set 2"
        );
    }
}

/// The shield may be changed too: then the two-hander may take its place,
/// and the advice says the shield comes off, with the numbers without it.
#[test]
#[ignore]
fn a_shield_a_two_hander_takes_the_hand_of_is_said_to_come_off() {
    let mut p = Player::new(|x| x);
    p.wears(
        "Weapon 1",
        "Rarity: RARE\nTest Club\nWooden Club\nItem Level: 80\nImplicits: 0\n+30 to maximum Life\n",
    );
    p.wears(
        "Weapon 2",
        "Rarity: RARE\nTest Ward\nSplintered Tower Shield\nImplicits: 0\n+400 to maximum Life\n",
    );
    let at = p.uses("Boneshatter", &[]);
    let mut req = ask(&["Weapon 1", "Weapon 2"]);
    // (No kind of off-hand goes with it, so none takes the shield's place.)
    req.slot_kinds
        .insert("Weapon 1".into(), vec!["Two Hand Mace".into()]);
    let advice = p.advice(&req, Some(at));
    assert!(
        advice
            .moves
            .iter()
            .any(|m| m.text.starts_with("Take off Test Ward")),
        "says nothing of the shield"
    );
    let said = advice.after.as_ref().unwrap().life.unwrap();
    p.follows(&advice);
    let made = p.calc.output(&["Life".into()], false, Some(at)).unwrap().1;
    let made = made["Life"].as_f64().unwrap();
    assert!(close(said, made), "life: said {said}, made {made}");
}

/// A result put in the order to buy it (`next_buys`): every step still
/// meets what the build met, by PoB, the numbers run on to the finished
/// result's, and the app's own score of a build is the search's.
#[test]
#[ignore = "needs a clone of PathOfBuilding-PoE2 (POE2_PRICER_POB_DIR)"]
fn the_next_buys_hold_at_every_step() {
    use pricer_core::next_buys::{BUYS, buys, score};
    let mut p = Player::new(|x| x);
    let ask = OptimizeRequest {
        goal: "damage".into(),
        balance: Some(0.75),
        rares: false,
        passives: false,
        seconds: 25,
        ..OptimizeRequest::default()
    };
    let info = p.calc.optimize(&ask, None, &mut |_| {}).unwrap();
    let build = p.calc.loaded.clone().unwrap().0;
    // The search's score, asked of the app: the last move's is the end's.
    let (before, after) = (info.before.as_ref().unwrap(), info.after.as_ref().unwrap());
    let ends = info.moves.last().unwrap().score_after / info.goal_start.unwrap();
    let ours = score(&ask, before, after);
    assert!((ours / ends - 1.0).abs() < 1e-6, "{ours} {ends}");
    // Prices of their own for each: the later, the dearer.
    let mut all = buys(&info, &BTreeSet::new(), true, None);
    for (at, b) in all.iter_mut().enumerate().filter(|(_, b)| !b.free) {
        b.price = Some(1.0 + at as f64);
    }
    let of = NextBuysAsk::new(std::fs::read_to_string(build).unwrap(), all, &ask, None);
    let dir = std::env::var("POE2_PRICER_POB_DIR").unwrap();
    let pob = find(&dir).unwrap();
    let calc_dir = p.calc.calc_dir.clone();
    let mut told = 0;
    let n = of
        .work_out(None, &|| Calc::start(&pob, &calc_dir), &mut |n| {
            assert!(n.working);
            told += 1;
        })
        .unwrap()
        .unwrap();
    assert_eq!(told, 1 + n.steps.len());
    assert!((n.before.score / before.score - 1.0).abs() < 1e-6);
    assert!(
        (n.all.score / after.score - 1.0).abs() < 0.01,
        "{} {}",
        n.all.score,
        after.score
    );
    assert!(n.steps.iter().filter(|s| !s.free).count() <= BUYS && n.steps.len() > 2);
    let mut last = 1.0;
    for s in &n.steps {
        let now = score(&ask, &n.before, &s.after);
        assert!(now > last, "{s:?}");
        last = now;
        assert!(s.after.short.is_empty(), "{s:?}");
        for (was, is, ends) in [
            (n.before.fire, s.after.fire, n.all.fire),
            (n.before.cold, s.after.cold, n.all.cold),
            (n.before.lightning, s.after.lightning, n.all.lightning),
        ] {
            // (The finished result may give one up; no step gives up more.)
            assert!(is >= was || is >= ends, "{s:?}");
        }
    }
}
