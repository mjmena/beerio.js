use std::fs;
use std::sync::{Arc, RwLock};
use std::collections::HashMap;
use tokio::sync::broadcast;
use crate::model::MissionsData;

#[derive(Clone, Debug)]
pub enum LobbyEvent {
    /// Someone joined, left or was renamed. Carries everyone, so a client that missed
    /// events (locked phone) is right again after the next one.
    Players(Vec<String>),
    GameStarted,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LobbyStatus {
    Waiting,
    Started,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub name: String,
    pub is_traitor: bool,
    /// Open event streams. A reload briefly has two.
    pub connections: usize,
}

impl Player {
    pub fn new(name: String) -> Self {
        Player { name, is_traitor: false, connections: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct Lobby {
    pub players: Vec<Player>,
    pub status: LobbyStatus,
    pub seed: String,
    pub tx: broadcast::Sender<LobbyEvent>,
}

impl Lobby {
    pub fn names(&self) -> Vec<String> {
        self.players.iter().map(|p| p.name.clone()).collect()
    }

    pub fn announce_players(&self) {
        let _ = self.tx.send(LobbyEvent::Players(self.names()));
    }

    pub fn player_mut(&mut self, name: &str) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.name == name)
    }

    /// Players are told apart by name only, so a second Sam becomes "Sam 2".
    pub fn free_name(&self, wanted: &str) -> String {
        let taken = |name: &str| self.players.iter().any(|p| p.name == name);
        if !taken(wanted) {
            return wanted.to_string();
        }
        (2..).map(|n| format!("{wanted} {n}")).find(|name| !taken(name)).unwrap()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub missions: Arc<MissionsData>,
    pub lobbies: Arc<RwLock<HashMap<String, Lobby>>>,
}

impl AppState {
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let content = fs::read_to_string("missions.json")?;
        let missions: MissionsData = serde_json::from_str(&content)?;
        Ok(Self {
            missions: Arc::new(missions),
            lobbies: Arc::new(RwLock::new(HashMap::new())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_a_number() {
        let (tx, _) = broadcast::channel(1);
        let mut lobby = Lobby { players: vec![], status: LobbyStatus::Waiting, seed: "1".into(), tx };
        for expected in ["Sam", "Sam 2", "Sam 3"] {
            let name = lobby.free_name("Sam");
            assert_eq!(name, expected);
            lobby.players.push(Player::new(name));
        }
    }
}
