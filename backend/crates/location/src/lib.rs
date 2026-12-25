//! Location service – Indian states / UTs, cities and the site parameters
//! derived from them (seismic zone, basic wind speed, coastal exposure,
//! local units and commonly available masonry).
//!
//! The seed data lives in `data/locations.json` and is **versioned data, not
//! code**: codes such as IS 1893 change (the 2025 seismic map was issued and
//! then withdrawn), so the client's engineering team must review and maintain
//! it. Every value can be overridden per project in the intake.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocationDb {
    pub version: String,
    pub reviewed: bool,
    pub notes: String,
    pub states: Vec<State>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    pub code: String,
    pub name: String,
    pub kind: StateKind,
    /// Unit used locally to trade sand / aggregate.
    pub sand_unit: SandUnit,
    /// Masonry types commonly available, in order of popularity.
    pub common_masonry: Vec<String>,
    pub cities: Vec<City>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateKind {
    State,
    UnionTerritory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandUnit {
    M3,
    Brass,
    Cft,
    Tonne,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct City {
    pub name: String,
    pub district: String,
    /// IS 1893 (Part 1) seismic zone: 2, 3, 4 or 5.
    pub seismic_zone: u8,
    /// IS 875 (Part 3) basic wind speed, m/s.
    pub wind_speed: u16,
    /// Within ~a few km of the sea – IS 456 "severe" exposure by default.
    pub coastal: bool,
}

/// Site parameters resolved for a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SiteContext {
    pub state_code: String,
    pub state_name: String,
    pub city: String,
    pub seismic_zone: u8,
    pub wind_speed: u16,
    pub coastal: bool,
    pub sand_unit: SandUnit,
    pub common_masonry: Vec<String>,
    /// True when the values came from reviewed data (false = seed data).
    pub data_reviewed: bool,
}

static DB: OnceLock<LocationDb> = OnceLock::new();

/// The built-in location database.
pub fn db() -> &'static LocationDb {
    DB.get_or_init(|| serde_json::from_str(include_str!("../data/locations.json")).expect("valid locations.json"))
}

impl LocationDb {
    pub fn state(&self, code: &str) -> Option<&State> {
        self.states.iter().find(|s| s.code.eq_ignore_ascii_case(code))
    }

    /// Resolve the site context for a state + city. When the city is not in the
    /// list (smaller towns) the state's first city is used as a starting point
    /// and the caller must ask the user to confirm the zone values.
    pub fn resolve(&self, state_code: &str, city: &str) -> Option<(SiteContext, bool)> {
        let st = self.state(state_code)?;
        let (c, exact) = match st.cities.iter().find(|c| c.name.eq_ignore_ascii_case(city)) {
            Some(c) => (c, true),
            None => (st.cities.first()?, false),
        };
        Some((
            SiteContext {
                state_code: st.code.clone(),
                state_name: st.name.clone(),
                city: if exact { c.name.clone() } else { city.to_string() },
                seismic_zone: c.seismic_zone,
                wind_speed: c.wind_speed,
                coastal: c.coastal,
                sand_unit: st.sand_unit,
                common_masonry: st.common_masonry.clone(),
                data_reviewed: self.reviewed,
            },
            exact,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_states_and_uts_present() {
        let db = db();
        assert_eq!(db.states.iter().filter(|s| s.kind == StateKind::State).count(), 28);
        assert_eq!(db.states.iter().filter(|s| s.kind == StateKind::UnionTerritory).count(), 8);
        for s in &db.states {
            assert!(!s.cities.is_empty(), "{} has no cities", s.name);
            for c in &s.cities {
                assert!((2..=5).contains(&c.seismic_zone), "{}", c.name);
                assert!((33..=55).contains(&c.wind_speed), "{}", c.name);
            }
        }
    }

    #[test]
    fn resolve_mumbai() {
        let (ctx, exact) = db().resolve("MH", "mumbai").unwrap();
        assert!(exact);
        assert_eq!(ctx.seismic_zone, 3);
        assert!(ctx.coastal);
        assert_eq!(ctx.sand_unit, SandUnit::Brass);
    }
}
