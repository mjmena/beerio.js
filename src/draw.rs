//! What a seed draws, ready for the templates: missions with their random extras resolved, and
//! the "walls" that list every option with the drawn ones lit.
//!
//! People share links with seeds in them. The order of the rolls is part of what a seed means,
//! so changing it changes what those links show.

use crate::model::{self, Extra, Mission, MissionsData, Pick};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

pub struct Part {
    pub name: String,
    pub img: String,
}

pub struct Card {
    pub name: String,
    /// Escaped HTML, safe to render as is. `*word*` in missions.json becomes `<em>`.
    pub description: String,
    pub details: Vec<String>,
    pub extras: Vec<CardExtra>,
    /// Drawn for this seed: shown open and in colour.
    pub lit: bool,
}

/// An extra with its random part settled.
pub enum CardExtra {
    Item(Part),
    Loadout(Vec<Part>),
    Number(String),
    Checklist(Vec<Part>),
    Race(Box<Card>),
}

pub struct Thumb {
    pub name: &'static str,
    pub img: String,
    pub lit: bool,
}

pub fn random_seed() -> String {
    rand::thread_rng().gen::<u32>().to_string()
}

/// All draws for a seed start from here, so everyone who opens a shared link sees
/// the same draw. Editing the missions can change it.
fn seeded_rng(seed: &str) -> StdRng {
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    StdRng::seed_from_u64(hasher.finish())
}

fn emphasize(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let parts: Vec<&str> = text.split('*').collect();
    // An unpaired asterisk is just an asterisk.
    if parts.len() % 2 == 0 {
        return text;
    }
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { format!("<em>{part}</em>") } else { part.to_string() })
        .collect()
}

fn image(kind: &str, name: &str) -> String {
    format!("/assets/{}/{}.webp", kind, name.to_lowercase().replace(' ', "_"))
}

fn item_part(item: &str) -> Part {
    Part { name: item.replace('_', " "), img: format!("/assets/items/{item}.png") }
}

const PARTS: [(&str, &[&str]); 4] = [
    ("characters", model::CHARACTERS),
    ("karts", model::KARTS),
    ("wheels", model::WHEELS),
    ("gliders", model::GLIDERS),
];

fn roll_loadout(rng: &mut StdRng) -> Vec<Part> {
    PARTS
        .iter()
        .map(|(kind, names)| {
            let name = names.choose(rng).unwrap();
            Part { name: name.to_string(), img: image(kind, name) }
        })
        .collect()
}

/// A mission with its extras rolled.
struct Roll<'a> {
    mission: &'a Mission,
    card: Card,
    /// The race mission among the card's extras, which is for the first race.
    race: Option<&'a Mission>,
}

impl<'a> Roll<'a> {
    /// Takes the race mission out of the card, for pages that show it on its own.
    fn split(mut self) -> (Card, Option<(&'a Mission, Card)>) {
        let at = self.card.extras.iter().position(|extra| matches!(extra, CardExtra::Race(_)));
        let race = match at.map(|at| self.card.extras.remove(at)) {
            Some(CardExtra::Race(card)) => self.race.map(|mission| (mission, *card)),
            _ => None,
        };
        (self.card, race)
    }
}

pub struct Coop {
    pub grand_prix: Vec<Card>,
    /// Only when the Grand Prix mission brings race missions.
    pub race: Option<Race>,
}

/// One race of a Grand Prix, with a race mission of its own.
pub struct Race {
    /// Counted from 1.
    pub number: usize,
    /// How many races get a race mission.
    pub of: usize,
    /// Every race mission, with this race's lit.
    pub missions: Vec<Card>,
}

/// Every mission, by the page section it is listed under.
pub type Sections = Vec<(&'static str, Vec<Card>)>;

/// All the missions, and what each seed draws from them.
pub struct Missions(MissionsData);

impl Missions {
    /// Fails with what is wrong when a mission could not be drawn or shown.
    pub fn new(data: MissionsData) -> Result<Self, String> {
        data.check()?;
        Ok(Self(data))
    }

    pub fn count(&self) -> usize {
        self.0.missions.len() + self.0.coop_granprix.len() + self.0.coop_race.len()
    }

    /// Every solo mission, with this seed's two lit.
    pub fn solo(&self, seed: &str) -> Vec<Card> {
        let mut rng = seeded_rng(seed);
        let chosen: Vec<&Mission> = self.0.missions.choose_multiple(&mut rng, 2).collect();
        let drawn = chosen
            .into_iter()
            .map(|mission| (mission, self.roll(mission, &mut rng).card))
            .collect();
        self.wall(&self.0.missions, drawn, seed)
    }

    /// Every co-op mission, with this seed's lit. A race past the last one is taken for the last.
    pub fn coop(&self, seed: &str, race_number: usize) -> Coop {
        let drawn = self.draw_coop(seed);
        let mission = drawn.mission;
        let (card, race) = drawn.split();
        let race = race.map(|first| {
            let of = mission.races();
            let number = race_number.clamp(1, of);
            let drawn = if number == 1 { first } else { self.later_race(first.0, seed, number) };
            Race { number, of, missions: self.wall(&self.0.coop_race, vec![drawn], seed) }
        });
        let grand_prix = self.wall(&self.0.coop_granprix, vec![(mission, card)], seed);
        Coop { grand_prix, race }
    }

    /// The race mission for a race after the first. None comes up twice before all of them have.
    fn later_race<'a>(&'a self, first: &'a Mission, seed: &str, number: usize) -> (&'a Mission, Card) {
        let mut order: Vec<&Mission> =
            self.0.coop_race.iter().filter(|mission| !std::ptr::eq(*mission, first)).collect();
        order.shuffle(&mut seeded_rng(&format!("{seed} races")));
        // The first race had the one that is missing, so that one comes up last.
        let at = (number - 2) % self.0.coop_race.len();
        let mission = order.get(at).copied().unwrap_or(first);
        (mission, self.roll(mission, &mut seeded_rng(&format!("{seed} race {number}"))).card)
    }

    /// Only the missions a game of Traitor Mode is played with: the same ones as in co-op.
    pub fn traitor(&self, seed: &str) -> Vec<Card> {
        let (card, race) = self.draw_coop(seed).split();
        std::iter::once(card).chain(race.map(|(_, card)| card)).collect()
    }

    /// Every mission in the game, none of them lit.
    pub fn everything(&self, seed: &str) -> Sections {
        let wall = |list| self.wall(list, vec![], seed);
        vec![
            ("Solo", wall(&self.0.missions)),
            ("Co-op Grand Prix", wall(&self.0.coop_granprix)),
            ("Co-op race", wall(&self.0.coop_race)),
        ]
    }

    fn draw_coop(&self, seed: &str) -> Roll<'_> {
        let mut rng = seeded_rng(seed);
        let mission = self.0.coop_granprix.choose(&mut rng).unwrap();
        self.roll(mission, &mut rng)
    }

    /// Don't reorder the rolls: see the top of this file.
    fn roll<'a>(&'a self, mission: &'a Mission, rng: &mut StdRng) -> Roll<'a> {
        let mut brought = None;
        let mut extras = vec![];
        for extra in &mission.extras {
            extras.push(match extra {
                Extra::Checklist { items } => {
                    CardExtra::Checklist(items.iter().map(|item| item_part(item)).collect())
                }
                Extra::Random(Pick::Item { from: Some(items) }) => {
                    CardExtra::Item(item_part(items.choose(rng).unwrap()))
                }
                Extra::Random(Pick::Item { from: None }) => {
                    CardExtra::Item(item_part(model::ITEMS.choose(rng).unwrap()))
                }
                Extra::Random(Pick::Loadout {}) => CardExtra::Loadout(roll_loadout(rng)),
                Extra::Random(Pick::Number { min, max, text }) => {
                    let number = rng.gen_range(*min..=*max);
                    CardExtra::Number(text.replace("{}", &number.to_string()))
                }
                Extra::Random(Pick::RaceMission { .. }) => {
                    let race = self.0.coop_race.choose(rng).unwrap();
                    brought = Some(race);
                    CardExtra::Race(Box::new(self.roll(race, rng).card))
                }
            });
        }
        let card = Card {
            name: mission.name.clone(),
            description: emphasize(&mission.description),
            details: mission.details.iter().map(|d| emphasize(d)).collect(),
            extras,
            lit: true,
        };
        Roll { mission, card, race: brought }
    }

    /// Every mission in the list, with the drawn ones in their usual place. The others get their
    /// random extras from the same seed, so they are ready to play when someone opens one.
    fn wall(&self, list: &[Mission], mut drawn: Vec<(&Mission, Card)>, seed: &str) -> Vec<Card> {
        list.iter()
            .map(|m| match drawn.iter().position(|(mission, _)| std::ptr::eq(*mission, m)) {
                Some(i) => drawn.swap_remove(i).1,
                None => Card { lit: false, ..self.roll(m, &mut seeded_rng(seed)).card },
            })
            .collect()
    }
}

/// Every racer, kart, wheel and glider, with this seed's loadout lit.
pub fn loadout_walls(seed: &str) -> Vec<Vec<Thumb>> {
    let loadout = roll_loadout(&mut seeded_rng(seed));
    PARTS
        .iter()
        .zip(loadout)
        .map(|((kind, names), pick)| {
            names
                .iter()
                .map(|name| Thumb { name: *name, img: image(kind, name), lit: *name == pick.name })
                .collect()
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A few made-up missions, so editing missions.json breaks no test.
    pub fn made_up_missions() -> MissionsData {
        serde_json::from_value(serde_json::json!({
            "missions": [
                { "name": "Fruit", "description": "", "extras": [{ "type": "random", "pick": "item" }] },
                { "name": "Kit", "description": "", "extras": [{ "type": "random", "pick": "loadout" }] },
                { "name": "Lap", "description": "", "extras": [
                    { "type": "random", "pick": "number", "min": 1, "max": 4, "text": "Race {}" },
                ] },
                { "name": "Plain", "description": "" },
            ],
            "coop_granprix": [
                { "name": "Relay", "description": "", "extras": [{ "type": "random", "pick": "race_mission" }] },
            ],
            "coop_race": [
                { "name": "Hands", "description": "" },
                { "name": "Eyes", "description": "" },
                { "name": "Feet", "description": "" },
            ],
        }))
        .unwrap()
    }

    fn made_up() -> Missions {
        Missions::new(made_up_missions()).unwrap()
    }

    fn real() -> Missions {
        Missions::new(serde_json::from_str(include_str!("../missions.json")).unwrap()).unwrap()
    }

    /// What an extra shows, by name.
    fn shown(extra: &CardExtra) -> Vec<String> {
        match extra {
            CardExtra::Item(part) => vec![part.name.clone()],
            CardExtra::Loadout(parts) | CardExtra::Checklist(parts) => {
                parts.iter().map(|part| part.name.clone()).collect()
            }
            CardExtra::Number(text) => vec![text.clone()],
            CardExtra::Race(race) => names(race),
        }
    }

    /// A card's name, followed by its extras.
    fn names(card: &Card) -> Vec<String> {
        std::iter::once(card.name.clone()).chain(card.extras.iter().flat_map(shown)).collect()
    }

    fn lit<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Vec<Vec<String>> {
        cards.into_iter().filter(|card| card.lit).map(names).collect()
    }

    /// The name of the mission for a race.
    fn race(missions: &Missions, seed: &str, number: usize) -> String {
        lit(&missions.coop(seed, number).race.unwrap().missions).concat().remove(0)
    }

    fn extras(json: serde_json::Value) -> Vec<Extra> {
        serde_json::from_value(json).unwrap()
    }

    fn all(sections: &Sections) -> impl Iterator<Item = &Card> {
        sections.iter().flat_map(|(_, cards)| cards)
    }

    #[test]
    fn emphasis_is_marked_up_and_html_escaped() {
        assert_eq!(emphasize("on *two* races"), "on <em>two</em> races");
        assert_eq!(emphasize("5 * 3 <b>"), "5 * 3 &lt;b&gt;");
    }

    /// If this fails, links that people have shared now show something else.
    #[test]
    fn a_seed_always_draws_the_same() {
        let missions = made_up();
        let kit = ["Kit", "Toad", "Sneeker", "Sponge", "Wario Wing"];
        assert_eq!(lit(&missions.solo("12")), [&kit[..], &["Lap", "Race 4"]]);
        assert_eq!(lit(&missions.coop("12", 1).grand_prix), [["Relay"]]);
        let races: Vec<String> = (1..=4).map(|number| race(&missions, "12", number)).collect();
        assert_eq!(races, ["Feet", "Hands", "Eyes", "Feet"]);

        let loadout: Vec<&str> =
            loadout_walls("12").iter().flatten().filter(|t| t.lit).map(|t| t.name).collect();
        assert_eq!(loadout, ["Bowser", "Landship", "Retro Off-Road", "Plane Glider"]);
    }

    /// If this fails, shared co-op and Traitor Mode links now show something else.
    #[test]
    fn a_seed_always_draws_the_same_in_co_op() {
        let mut data = made_up_missions();
        for (name, races) in [("Marathon", 48), ("Sprint", 4)] {
            data.coop_granprix.push(Mission {
                name: name.to_string(),
                extras: extras(serde_json::json!([
                    { "type": "random", "pick": "number", "min": 1, "max": races, "text": "{}" },
                    { "type": "random", "pick": "race_mission" },
                ])),
                ..data.coop_granprix[0].clone()
            });
        }
        let missions = Missions::new(data).unwrap();
        let draws: Vec<String> = (1..=8)
            .map(|seed| lit(&missions.traitor(&seed.to_string())).concat().join(" "))
            .collect();
        let pinned = [
            "Marathon 30 Feet",
            "Marathon 42 Eyes",
            "Marathon 35 Eyes",
            "Marathon 45 Feet",
            "Sprint 3 Feet",
            "Relay Feet",
            "Sprint 1 Eyes",
            "Relay Eyes",
        ];
        assert_eq!(draws, pinned);
    }

    #[test]
    fn walls_keep_every_mission_and_light_only_the_draw() {
        let missions = real();
        for seed in 0..200 {
            let seed = seed.to_string();
            let solo = missions.solo(&seed);
            assert_eq!(solo.len(), missions.0.missions.len());
            assert_eq!(lit(&solo).len(), 2);
            let coop = missions.coop(&seed, 1);
            assert_eq!(coop.grand_prix.len(), missions.0.coop_granprix.len());
            assert_eq!(lit(&coop.grand_prix).len(), 1);
            if let Some(race) = coop.race {
                assert_eq!(race.missions.len(), missions.0.coop_race.len());
                assert_eq!(lit(&race.missions).len(), 1);
            }
        }
    }

    #[test]
    fn every_race_has_another_mission_in_the_same_grand_prix() {
        let missions = real();
        let mut lengths = std::collections::BTreeSet::new();
        for seed in 0..200 {
            let seed = seed.to_string();
            let first = missions.coop(&seed, 1);
            let Some(Race { of, .. }) = first.race else { continue };
            lengths.insert(of);
            let mut seen = std::collections::BTreeSet::new();
            for number in 1..=of {
                let coop = missions.coop(&seed, number);
                assert_eq!(lit(&coop.grand_prix), lit(&first.grand_prix));
                assert_eq!(coop.race.unwrap().number, number);
                assert!(seen.insert(race(&missions, &seed, number)), "{seed}: {seen:?}");
            }
        }
        assert_eq!(Vec::from_iter(lengths), [2, 4]);
    }

    #[test]
    fn a_race_that_does_not_exist_is_taken_for_the_nearest() {
        let missions = made_up();
        for (asked, number) in [(0, 1), (5, 4), (usize::MAX, 4)] {
            assert_eq!(missions.coop("12", asked).race.unwrap().number, number);
        }
    }

    #[test]
    fn traitor_mode_plays_the_co_op_draw() {
        let missions = real();
        for seed in 0..200 {
            let seed = seed.to_string();
            let coop = missions.coop(&seed, 1);
            let traitor = missions.traitor(&seed);
            assert!(traitor.iter().all(|card| card.lit));
            assert_eq!(lit(&traitor), lit(coop.grand_prix.iter().chain(coop.race.iter().flat_map(|race| &race.missions))));
        }
    }

    #[test]
    fn everything_lists_each_mission_unlit() {
        let missions = made_up();
        let sections = missions.everything("1");
        let names: Vec<&str> = all(&sections).map(|card| card.name.as_str()).collect();
        assert_eq!(names, ["Fruit", "Kit", "Lap", "Plain", "Relay", "Hands", "Eyes", "Feet"]);
        assert!(all(&sections).all(|card| !card.lit));
    }

    #[test]
    fn missions_that_share_a_name_are_not_mixed_up() {
        let mut data = made_up_missions();
        for (number, mission) in data.missions.iter_mut().enumerate() {
            mission.name = "Twin".to_string();
            mission.description = number.to_string();
        }
        let missions = Missions::new(data).unwrap();
        for seed in 0..50 {
            let solo = missions.solo(&seed.to_string());
            assert_eq!(lit(&solo).len(), 2);
            let order: Vec<&str> = solo.iter().map(|card| card.description.as_str()).collect();
            assert_eq!(order, ["0", "1", "2", "3"]);
        }
    }

    #[test]
    fn jack_of_all_trades_lists_every_item() {
        let sections = real().everything("1");
        let jack = all(&sections).find(|card| card.name == "Jack of All Trades").unwrap();
        assert_eq!(names(jack).len(), 1 + model::ITEMS.len());
    }

    #[test]
    fn missions_that_were_not_drawn_still_pick_their_extras() {
        let sections = real().everything("12");
        let find = |name: &str| all(&sections).find(|c| c.name == name).unwrap();
        assert!(matches!(find("Picky Drinker").extras[..], [CardExtra::Item(_)]));
        assert!(matches!(find("Tavern Brawler").extras[..], [CardExtra::Number(_)]));
        assert_eq!(names(find("Randomizer")).len(), 1 + 4);
        assert!(matches!(find("Mission Marathon").extras[..], [CardExtra::Race(_)]));
    }

    #[test]
    fn a_mission_shows_all_its_extras_in_order() {
        let mut data = made_up_missions();
        data.missions[3].extras = extras(serde_json::json!([
            { "type": "checklist", "items": ["boo", "coin"] },
            { "type": "random", "pick": "number", "min": 7, "max": 7, "text": "{} gulps" },
            { "type": "random", "pick": "item", "from": ["bob-omb", "super_horn"] },
        ]));
        let missions = Missions::new(data).unwrap();
        let mut items = std::collections::BTreeSet::new();
        for seed in 0..50 {
            let sections = missions.everything(&seed.to_string());
            let plain = names(all(&sections).find(|card| card.name == "Plain").unwrap());
            assert_eq!(plain[..4], ["Plain", "boo", "coin", "7 gulps"]);
            items.insert(plain[4].clone());
        }
        assert_eq!(Vec::from_iter(items), ["bob-omb", "super horn"]);
    }

    #[test]
    fn a_race_mission_keeps_its_extras_when_a_grand_prix_mission_brings_it() {
        let mut data = made_up_missions();
        for race in &mut data.coop_race {
            race.extras = extras(serde_json::json!([{ "type": "random", "pick": "item" }]));
        }
        let missions = Missions::new(data).unwrap();
        for number in 1..=4 {
            assert_eq!(lit(&missions.coop("12", number).race.unwrap().missions)[0].len(), 2);
        }
        assert_eq!(missions.traitor("12")[1].extras.len(), 1);
        let sections = missions.everything("12");
        let relay = all(&sections).find(|card| card.name == "Relay").unwrap();
        assert_eq!(names(relay).len(), 3);
    }

    #[test]
    fn loadout_lights_one_of_each_part() {
        for wall in loadout_walls("12") {
            assert_eq!(wall.iter().filter(|t| t.lit).count(), 1);
        }
    }
}
