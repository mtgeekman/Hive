//! What the task list costs as it grows (7b.50, the user's question of 2026-12-16 on moving it to
//! a database). Not a check: run by hand, in release, on a copy of a real `tasks.json`.
//!
//! `TASKS_FROM=<file> cargo test -p hive-core --release --test tasks_cost -- --ignored --nocapture`

use std::fs;
use std::time::Instant;

use hive_core::tasks::{Author, Include, Stamp, Status, TaskChange, TasksStore, slice_text};
use serde_json::{Value, json};

const RUNS: usize = 21;

/// The middle and the slowest of `RUNS` runs, in milliseconds.
fn timed(mut run: impl FnMut()) -> String {
    let mut took: Vec<f64> = (0..RUNS)
        .map(|_| {
            let at = Instant::now();
            run();
            at.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    took.sort_by(f64::total_cmp);
    format!("{:.1} ms (slowest {:.1})", took[RUNS / 2], took[RUNS - 1])
}

/// `phases` repeated until they hold `wanted` items, each copy with ids of its own.
fn grown(phases: &[Value], wanted: usize) -> (Vec<Value>, usize) {
    let (mut out, mut held) = (Vec::new(), 0);
    for copy in 0.. {
        for phase in phases {
            if held >= wanted {
                return (out, held);
            }
            let mut phase = phase.clone();
            phase["id"] = json!(format!("{}c{copy}", phase["id"].as_str().unwrap()));
            for item in phase["items"].as_array_mut().unwrap() {
                item["id"] = json!(format!("{}c{copy}", item["id"].as_str().unwrap()));
                held += 1;
            }
            out.push(phase);
        }
    }
    unreachable!()
}

#[test]
#[ignore = "a measurement, run by hand on a copy of a real list"]
fn the_cost_by_size() {
    let from = std::env::var("TASKS_FROM").expect("TASKS_FROM names a tasks.json");
    let real: Value = serde_json::from_str(&fs::read_to_string(from).unwrap()).unwrap();
    let projects = real["projects"].as_object().unwrap();
    let count = |list: &Value| -> usize {
        let phases = list["phases"].as_array().unwrap();
        phases
            .iter()
            .map(|p| p["items"].as_array().unwrap().len())
            .sum()
    };
    let (largest, list) = projects.iter().max_by_key(|(_, l)| count(l)).unwrap();
    let total: usize = projects.values().map(&count).sum();

    let mut sizes = vec![(format!("as it is, {total} items"), real.clone())];
    for wanted in [10_000, 50_000] {
        // Every project grown alike, then all of it in the largest one.
        let mut spread = real.clone();
        for (_, list) in spread["projects"].as_object_mut().unwrap() {
            let now = count(list);
            if now > 0 {
                let phases = list["phases"].as_array().unwrap().clone();
                list["phases"] = json!(grown(&phases, now * wanted / total).0);
            }
        }
        sizes.push((format!("{wanted} items over every project"), spread));
        let mut one = real.clone();
        let phases = list["phases"].as_array().unwrap();
        one["projects"][largest]["phases"] = json!(grown(phases, wanted).0);
        sizes.push((format!("{wanted} items in one project"), one));
    }

    for (name, file) in sizes {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tasks.json");
        fs::write(&path, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
        let load = timed(|| drop(TasksStore::load(tmp.path())));
        let (mut store, notice) = TasksStore::load(tmp.path());
        assert_eq!(notice, None);
        let list = store.get(largest);
        // The last item: the longest look-up.
        let phase = list.phases.iter().rev().find(|p| !p.items.is_empty());
        let id = phase.unwrap().items.last().unwrap().id.clone();
        let mut on = false;
        let change = timed(|| {
            on = !on;
            let status = if on { Status::Active } else { Status::Planned };
            let change = TaskChange {
                status: Some(status),
                ..TaskChange::default()
            };
            let stamp = Stamp {
                by: Author::User,
                at_ms: 1,
            };
            store.update_task(largest, &id, change, stamp).unwrap();
        });
        let counts = timed(|| drop(store.open_counts()));
        let read = timed(|| drop(slice_text(&store.get(largest), Include::default())));
        let send = timed(|| drop(serde_json::to_string(&store.get(largest)).unwrap()));
        let sent = serde_json::to_string(&store.get(largest)).unwrap().len();
        println!(
            "{name}: file {:.1} MB\n  load {load}\n  one change, saved {change}\n  counts {counts}\n  read_tasks {read}\n  largest list to the page {send}, {:.1} MB",
            fs::metadata(&path).unwrap().len() as f64 / 1e6,
            sent as f64 / 1e6
        );
    }
}
