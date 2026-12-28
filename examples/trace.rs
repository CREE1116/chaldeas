//! `trace <data dir> <scenarios.jsonl> [expected.jsonl [fixture.jsonl]]`: replay scenarios and, given
//! the original's traces, list where the two differ; short equal scenarios go to the fixture. $ATLAS names a folder with svt/, field/, common-release/, skill/ and NP/ JSON.
use chaldeas::{battle::Battle, gamedata::{load, load_atlas}, state::digest};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn run(o: &Value) -> Vec<Value> {
    let mut o = o.as_object().unwrap().clone();
    o.insert("scripted".into(), true.into());
    let mut b = match Battle::from_scenario(&o) {
        Ok(b) => b,
        Err(e) => return vec![json!({ "error": e })],
    };
    let mut out = vec![];
    let actions = o["actions"].as_array().unwrap().iter().map(|a| a.as_object().unwrap());
    for a in std::iter::once(None).chain(actions.map(Some)) {
        match a.map_or(Ok(()), |a| b.act(a)).and_then(|_| b.state()) {
            Ok(s) => out.push(s),
            Err(e) => {
                out.push(json!({ "error": e }));
                break;
            }
        }
    }
    out
}

/// First difference as (path, ours, theirs).
fn diff(p: &str, a: &Value, b: &Value) -> Option<(String, String, String)> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() => {
            x.iter().find_map(|(k, v)| diff(&format!("{p}.{k}"), v, y.get(k).unwrap_or(&Value::Null)))
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (v, w))| diff(&format!("{p}[{i}]"), v, w))
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => None,
        _ => (a != b).then(|| (p.to_string(), a.to_string(), b.to_string())),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    load(args[1].as_ref()).unwrap();
    if let Ok(dir) = std::env::var("ATLAS") {
        load_atlas(dir.as_ref()).unwrap();
    }
    let read = |p: &str| -> Vec<Value> {
        std::fs::read_to_string(p).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    };
    let scenarios = read(&args[2]);
    let Some(expected) = args.get(3).map(|p| read(p)) else {
        for s in &scenarios {
            println!("{}", Value::from(run(s)));
        }
        return;
    };
    let mut fixture = String::new();
    let (mut same, mut steps, mut both_err, mut skipped) = (0, 0, 0, 0);
    let mut failures: BTreeMap<String, usize> = BTreeMap::new();
    let mut kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    'next: for (n, (s, want)) in scenarios.iter().zip(&expected).enumerate() {
        let got = run(s);
        let want = want.as_array().unwrap();
        for i in 0..want.len().max(got.len()) {
            let action = if i == 0 { "init".into() } else { s["actions"][i - 1].to_string() };
            let mut add = |k: String, d: String| kinds.entry(k).or_default().push(format!("#{n} step {i} {action}: {d}"));
            let (Some(g), Some(w)) = (got.get(i), want.get(i)) else {
                add("length".into(), format!("ours {} theirs {}", got.last().unwrap()["error"], want.last().unwrap()["error"]));
                continue 'next;
            };
            steps += 1;
            match (g.get("error"), w.get("error")) {
                // What only exists online: the port refuses, the original goes on without.
                (Some(e), _) if e.as_str().unwrap().contains(": add it with") => {
                    skipped += 1;
                    let what = e.as_str().unwrap().split(" is not").next().unwrap();
                    *failures.entry(format!("online only: {what}")).or_default() += 1;
                    continue 'next;
                }
                // The original's undo forgets some values (lastHitBy, the buff counter), so stop here.
                (Some(e), Some(w)) => {
                    both_err += 1;
                    let place = w.as_str().unwrap().split("/battle/").nth(1).unwrap_or(w.as_str().unwrap());
                    *failures.entry(format!("both fail: {e} | {}", place.split(')').next().unwrap())).or_default() += 1;
                    continue 'next;
                }
                (Some(e), None) => {
                    add(format!("ours fails: {e}"), String::new());
                    continue 'next;
                }
                // Refused by the test driver, not by the simulator (nobody in that place).
                (None, Some(e)) if e.as_str().unwrap().contains("#0      act") => {
                    both_err += 1;
                    continue 'next;
                }
                (None, Some(e)) => {
                    add(format!("theirs fails: {e}"), String::new());
                    continue 'next;
                }
                (None, None) => {
                    if let Some((p, a, b)) = diff("", g, w) {
                        let key: String = p.chars().filter(|c| !c.is_ascii_digit()).collect();
                        add(key, format!("{p} ours {a} theirs {b}"));
                        continue 'next;
                    }
                }
            }
        }
        same += 1;
        if args.len() > 4 && s.to_string().len() < 40000 && n % 4 == 0 {
            let states: Vec<String> = want.iter().map(|w| digest(w).to_string()).collect();
            fixture += &format!("{}\n", json!({ "scenario": s, "states": states }));
        }
    }
    if let Some(p) = args.get(4) {
        std::fs::write(p, fixture).unwrap();
    }
    for (k, n) in &failures {
        println!("x {n}: {k}");
    }
    for (k, l) in &kinds {
        println!("== {} x {k}", l.len());
        for x in l.iter().take(4) {
            println!("   {}", x.chars().take(400).collect::<String>());
        }
    }
    println!("{same}/{} scenarios equal; {steps} states compared, {both_err} scenarios ended by an action that fails on both sides, {skipped} scenarios stopped at online-only data", expected.len());
}
