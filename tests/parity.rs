//! Replays stored scenarios and compares every state with what Chaldea itself gave (as hashes).
//! `trace <data> <scenarios> <traces> <fixture>` writes the fixture from the original's traces.
use chaldeas::{battle::Battle, gamedata::load, state::digest};
use serde_json::Value;

#[test]
fn same_as_the_original() {
    let dir = std::env::var_os("CHALDEA_DATA").unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/data").into());
    load(dir.as_ref()).expect("game data (see README)");
    let mut states = 0;
    for (n, line) in include_str!("parity.jsonl").lines().enumerate() {
        let o: Value = serde_json::from_str(line).unwrap();
        let mut s = o["scenario"].as_object().unwrap().clone();
        // The app has no hand, dice or enemy AI: those come from the scenario.
        s.insert("scripted".into(), true.into());
        let s = &s;
        let mut b = Battle::from_scenario(s).unwrap();
        for (i, want) in o["states"].as_array().unwrap().iter().enumerate() {
            if i > 0 {
                b.act(s["actions"][i - 1].as_object().unwrap()).unwrap();
            }
            assert_eq!(digest(&b.state().unwrap()).to_string(), want.as_str().unwrap(), "scenario {n} after action {i}");
            states += 1;
        }
    }
    assert!(states > 500);
}
