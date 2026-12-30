use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mission {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub details: Vec<String>,
    /// Rolled and shown in this order.
    #[serde(default)]
    pub extras: Vec<Extra>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Extra {
    /// Picked by the seed.
    Random(Pick),
    /// Items to tick off as they are used or found.
    Checklist { items: Vec<String> },
}

// The empty braces matter: serde lets unknown keys through on variants without fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "pick", rename_all = "snake_case", deny_unknown_fields)]
pub enum Pick {
    /// One of the items in `from`, or of all items without it.
    Item { from: Option<Vec<String>> },
    Loadout {},
    /// From `min` up to and including `max`. It takes the place of `{}` in `text`.
    Number { min: u32, max: u32, text: String },
    /// A new one for each of the first `races` races.
    RaceMission {
        #[serde(default = "races_in_a_grand_prix")]
        races: usize,
    },
}

fn races_in_a_grand_prix() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MissionsData {
    pub missions: Vec<Mission>,
    pub coop_granprix: Vec<Mission>,
    pub coop_race: Vec<Mission>,
}

impl MissionsData {
    /// Finds mistakes that would otherwise only show once someone draws the mission.
    pub fn check(&self) -> Result<(), String> {
        if self.missions.len() < 2 {
            return Err("missions needs at least two missions".to_string());
        }
        for (key, list) in [("coop_granprix", &self.coop_granprix), ("coop_race", &self.coop_race)] {
            if list.is_empty() {
                return Err(format!("{key} needs at least one mission"));
            }
        }
        for (list, races_allowed) in
            [(&self.missions, 0), (&self.coop_granprix, 1), (&self.coop_race, 0)]
        {
            for mission in list {
                mission.check(races_allowed).map_err(|e| format!("{}: {e}", mission.name))?;
            }
        }
        Ok(())
    }
}

impl Mission {
    /// How many races it brings a race mission for.
    pub fn races(&self) -> usize {
        self.extras
            .iter()
            .find_map(|extra| match extra {
                Extra::Random(Pick::RaceMission { races }) => Some(*races),
                _ => None,
            })
            .unwrap_or(0)
    }

    fn check(&self, races_allowed: usize) -> Result<(), String> {
        for extra in &self.extras {
            match extra {
                Extra::Checklist { items } => check_items(items)?,
                Extra::Random(Pick::Item { from: Some(items) }) => check_items(items)?,
                Extra::Random(Pick::Number { min, max, text }) => {
                    if min > max {
                        return Err(format!("min {min} is above max {max}"));
                    }
                    if text.matches("{}").count() != 1 {
                        return Err(format!("text {text:?} needs one {{}} for the number"));
                    }
                }
                Extra::Random(Pick::RaceMission { races: 0 }) => {
                    return Err("races must be at least 1".to_string());
                }
                Extra::Random(
                    Pick::Item { from: None } | Pick::Loadout {} | Pick::RaceMission { .. },
                ) => {}
            }
        }
        let is_race = |extra: &&Extra| matches!(extra, Extra::Random(Pick::RaceMission { .. }));
        if self.extras.iter().filter(is_race).count() > races_allowed {
            return Err("only a Grand Prix mission can bring a race mission, and only one".to_string());
        }
        Ok(())
    }
}

fn check_items(items: &[String]) -> Result<(), String> {
    if items.is_empty() {
        return Err("a list of items is empty".to_string());
    }
    for (i, item) in items.iter().enumerate() {
        if !ITEMS.contains(&item.as_str()) {
            return Err(format!("there is no item {item:?}"));
        }
        if items[..i].contains(item) {
            return Err(format!("{item:?} is listed twice"));
        }
    }
    Ok(())
}

// Constants for Random Generation
pub const ITEMS: &[&str] = &[
    "coin", "banana", "triple_banana", "green_shell", "triple_green_shells",
    "red_shell", "triple_red_shells", "mushroom", "triple_mushrooms", "golden_mushroom",
    "super_star", "lightning", "bob-omb", "boo", "fire_flower", "boomerang_flower",
    "piranha_plant", "bullet_bill", "spiny_shell", "super_horn", "blooper", "crazy_eight",
];

pub const KARTS: &[&str] = &[
    "Standard Kart", "Pipe Frame", "B Dasher", "Mach 8", "Steel Driver", "Cat Cruiser",
    "Circuit Special", "Tri-Speeder", "Badwagon", "Prancer", "Biddybuggy", "Landship",
    "Sneeker", "Sports Coupe", "GLA", "W 25 Silver Arrow", "300 SL Roadster", "Blue Falcon",
    "Tanooki Kart", "Bone Rattler", "Inkstriker", "Master Cycle", "Streetle", "P-Wing",
    "Koopa Clown", "Standard Bike", "Comet", "Sport Bike", "The Duke", "Flame Rider",
    "Varmint", "Mr. Scooty", "Jet Bike", "Yoshi Bike", "Master Cycle Zero", "City Tripper",
];

pub const WHEELS: &[&str] = &[
    "Standard", "Monster", "Roller", "Slim", "Slick", "Metal", "Button", "Off-Road",
    "Sponge", "Wood", "Cushion", "Blue Standard", "Hot Monster", "Azure Roller",
    "Crimson Slim", "Cyber Slick", "Retro Off-Road", "GLA Tires", "Triforce Tires",
    "Leaf Tires", "Ancient Tires",
];

pub const GLIDERS: &[&str] = &[
    "Super Glider", "Cloud Glider", "Wario Wing", "Waddle Wing", "Peach Parasol",
    "Parachute", "Parafoil", "Flower Glider", "Bowser Kite", "Plane Glider",
    "MKTV Parafoil", "Hylian Kite", "Paper Glider", "Paraglider",
];

pub const CHARACTERS: &[&str] = &[
    "Baby Daisy", "Baby Luigi", "Baby Mario", "Baby Peach", "Baby Rosalina", "Birdo",
    "Cat Peach", "Dry Bones", "Lemmy", "Bowser Jr.", "Daisy", "Diddy Kong", "Iggy",
    "Inkling Boy", "Inkling Girl", "Isabelle", "Kamek", "Koopa Troopa", "Lakitu",
    "Larry", "Link", "Luigi", "Ludwig", "Mario", "Morton", "Pauline", "Peach",
    "Peachette", "Rosalina", "Roy", "Shy Guy", "Toad", "Toadette", "Villager",
    "Wendy", "Wiggler", "Yoshi", "Bowser", "Donkey Kong", "Dry Bowser", "Funky Kong",
    "King Boo", "Metal Mario", "Petey Piranha", "Pink Gold Peach", "Wario", "Waluigi",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn load(edit: impl FnOnce(&mut Value)) -> Result<(), String> {
        let mission = json!({ "name": "Any", "description": "" });
        let mut data = json!({
            "missions": [mission, mission],
            "coop_granprix": [mission],
            "coop_race": [mission],
        });
        edit(&mut data);
        serde_json::from_value::<MissionsData>(data).map_err(|e| e.to_string())?.check()
    }

    #[test]
    fn mistakes_are_refused_with_a_reason() {
        assert_eq!(load(|_| ()), Ok(()));
        let race = json!({ "type": "random", "pick": "race_mission" });
        assert_eq!(load(|data| data["coop_granprix"][0]["extras"] = json!([race])), Ok(()));

        let number = |min: u32, max: u32, text: &str| {
            json!([{ "type": "random", "pick": "number", "min": min, "max": max, "text": text }])
        };
        for (list, extras, reason) in [
            ("missions", json!([{ "type": "surprise" }]), "surprise"),
            ("missions", json!([{ "type": "random", "pick": "kart" }]), "kart"),
            ("missions", json!([{ "type": "random", "pick": "loadout", "form": 1 }]), "form"),
            ("missions", json!([{ "type": "random", "pick": "item", "form": ["boo"] }]), "form"),
            ("missions", json!([{ "type": "random", "pick": "item", "from": [] }]), "empty"),
            ("missions", json!([{ "type": "random", "pick": "item", "from": ["bo"] }]), "\"bo\""),
            ("missions", json!([{ "type": "checklist", "items": ["boo", "boo"] }]), "twice"),
            ("missions", json!([{ "type": "checklist", "items": ["boo"], "form": 1 }]), "form"),
            ("missions", number(5, 4, "Race {}"), "above"),
            ("missions", number(1, 4, "Race"), "{}"),
            ("missions", json!([race]), "race mission"),
            ("coop_race", json!([race]), "race mission"),
            ("coop_granprix", json!([race, race]), "only one"),
            (
                "coop_granprix",
                json!([{ "type": "random", "pick": "race_mission", "races": 0 }]),
                "at least 1",
            ),
        ] {
            let error = load(|data| data[list][0]["extras"] = extras.clone()).expect_err(reason);
            assert!(error.contains(reason), "{error}");
        }

        for (list, few) in [
            ("missions", json!([{ "name": "Alone", "description": "" }])),
            ("coop_granprix", json!([])),
            ("coop_race", json!([])),
        ] {
            assert!(load(|data| data[list] = few).unwrap_err().contains(list));
        }
        let old = load(|data| data["missions"][0]["needs_random_item"] = json!(true));
        assert!(old.unwrap_err().contains("needs_random_item"));
    }
}
