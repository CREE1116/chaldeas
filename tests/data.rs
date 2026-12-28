use chaldeas::gamedata::load;
#[test]
fn loads_everything() {
    let dir = std::env::var_os("CHALDEA_DATA").unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/data").into());
    let g = load(dir.as_ref()).expect("game data (see README)");
    for id in g.ids("skills") { g.skill(id).unwrap(); }
    for id in g.ids("tds") { g.td(id).unwrap(); }
    for id in g.ids("funcs") { g.func(id).unwrap(); }
    for id in g.ids("servants") { g.servant(id).unwrap(); }
    for id in g.ids("ces") { g.craft_essence(id).unwrap(); }
    for id in g.ids("ccs") { g.command_code(id).unwrap(); }
    for id in g.ids("mcs") { g.mystic_code(id).unwrap(); }
    let altria = g.servant_by_no(2).unwrap();
    assert_eq!((altria.id, altria.classId, altria.rarity), (100100, 1, 5));
    let (atk, hp) = altria.growth(4);
    assert_eq!((atk[89], hp[89]), (11221, 15150));
}
