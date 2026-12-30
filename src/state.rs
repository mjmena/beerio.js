use crate::draw::Missions;
use crate::lobby::Lobbies;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub missions: Arc<Missions>,
    pub lobbies: Lobbies,
}

impl AppState {
    pub fn new(missions: Missions) -> Self {
        Self {
            missions: Arc::new(missions),
            lobbies: Lobbies::default(),
        }
    }
}
