use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::line::application::{LineError, RunMessageSource};
use fogon_core::line::domain::{Field, RunMessage};

use super::{Emitted, Live, Tracker, fetch};

/// A source that follows a script: messages per run, runs that fail, runs Multica does not show.
#[derive(Default)]
struct Script {
    messages: Mutex<HashMap<String, Vec<RunMessage>>>,
    failing: Mutex<HashSet<String>>,
    gone: Mutex<HashSet<String>>,
    work_dirs: Mutex<HashMap<String, String>>,
    reads: Mutex<Vec<(String, u64)>>,
}

impl Script {
    fn say(&self, run: &str, count: u64) {
        let mut all = self.messages.lock().unwrap();
        let list = all.entry(run.to_owned()).or_default();
        let from = list.last().map_or(1, |m| m.seq + 1);
        for seq in from..from + count {
            list.push(RunMessage {
                seq,
                at: None,
                kind: "tool_use".to_owned(),
                tool: Some("Read".to_owned()),
                path: Some(Field {
                    text: format!("src/{seq}.rs"),
                    cut: false,
                }),
                command: None,
            });
        }
    }

    fn reads_of(&self, run: &str) -> usize {
        self.reads
            .lock()
            .unwrap()
            .iter()
            .filter(|(id, _)| id == run)
            .count()
    }
}

#[async_trait]
impl RunMessageSource for Script {
    async fn run_messages(&self, run: &RemoteId, after: u64) -> Result<Vec<RunMessage>, LineError> {
        self.reads.lock().unwrap().push((run.to_string(), after));
        if self.gone.lock().unwrap().contains(run.as_str()) {
            return Err(LineError::NotFound);
        }
        if self.failing.lock().unwrap().contains(run.as_str()) {
            return Err(LineError::Failed);
        }
        Ok(self
            .messages
            .lock()
            .unwrap()
            .get(run.as_str())
            .into_iter()
            .flatten()
            .filter(|m| m.seq > after)
            .cloned()
            .collect())
    }

    async fn run_work_dir(
        &self,
        _: &RemoteId,
        run: &RemoteId,
    ) -> Result<Option<String>, LineError> {
        Ok(self.work_dirs.lock().unwrap().get(run.as_str()).cloned())
    }
}

fn live(run: &str, created: i64, in_flight: bool) -> Live {
    Live {
        run: run.to_owned(),
        issue: RemoteId::new("issue").unwrap(),
        issue_key: "FOGO-1".to_owned(),
        agent: "developer".to_owned(),
        created_at: Timestamp(created),
        in_flight,
    }
}

fn script() -> Script {
    let script = Script::default();
    script
        .work_dirs
        .lock()
        .unwrap()
        .insert("r1".to_owned(), "/w/r/x".to_owned());
    script
}

async fn cycle(
    tracker: &mut Tracker,
    source: &Script,
    runs: &[Live],
    baseline: bool,
) -> Vec<Emitted> {
    let mut reads = Vec::new();
    for job in tracker.plan(runs) {
        let read = fetch(source, &job).await;
        reads.push((job, read));
    }
    tracker.apply(reads, baseline)
}

fn texts(emitted: &[Emitted]) -> Vec<&str> {
    emitted.iter().map(|e| e.line.text.as_str()).collect()
}

#[tokio::test]
async fn the_baseline_stores_without_announcing_and_new_lines_come_in_order() {
    let (source, mut tracker) = (script(), Tracker::default());
    source.say("r1", 2);
    let runs = [live("r1", 1, true)];
    assert!(cycle(&mut tracker, &source, &runs, true).await.is_empty());
    assert_eq!(tracker.last_lines("developer", "r1", 3).len(), 2);
    source.say("r1", 3);
    let emitted = cycle(&mut tracker, &source, &runs, false).await;
    assert_eq!(
        texts(&emitted),
        ["Read src/3.rs", "Read src/4.rs", "Read src/5.rs"]
    );
    assert_eq!(emitted[0].agent, "developer");
    // Nothing new, nothing announced; the cursor moved.
    assert!(cycle(&mut tracker, &source, &runs, false).await.is_empty());
    assert_eq!(source.reads.lock().unwrap().last().unwrap().1, 5);
    let last: Vec<String> = tracker
        .last_lines("developer", "r1", 3)
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(last, ["Read src/3.rs", "Read src/4.rs", "Read src/5.rs"]);
    assert_eq!(tracker.latest_run("developer"), Some("r1"));
}

#[tokio::test]
async fn a_run_waits_for_its_work_directory_unless_it_is_over() {
    let (source, mut tracker) = (script(), Tracker::default());
    source.say("r2", 1);
    let runs = [live("r2", 1, true)];
    assert!(cycle(&mut tracker, &source, &runs, false).await.is_empty());
    assert_eq!(source.reads_of("r2"), 0, "no work directory, no read");
    source
        .work_dirs
        .lock()
        .unwrap()
        .insert("r2".to_owned(), "/w/r/x".to_owned());
    assert_eq!(
        texts(&cycle(&mut tracker, &source, &runs, false).await),
        ["Read src/1.rs"]
    );
    // A run that ends without one is read once, and every path is `a file`.
    source.say("r3", 1);
    let ends = [live("r3", 2, true)];
    cycle(&mut tracker, &source, &ends, false).await;
    let ended = [live("r3", 2, false)];
    let emitted = cycle(&mut tracker, &source, &ended, false).await;
    assert_eq!(texts(&emitted), ["Read a file"]);
    assert_eq!(source.reads_of("r3"), 1);
}

#[tokio::test]
async fn a_finished_run_gets_one_last_read_and_is_no_longer_tracked() {
    let (source, mut tracker) = (script(), Tracker::default());
    source.say("r1", 1);
    cycle(&mut tracker, &source, &[live("r1", 1, true)], true).await;
    source.say("r1", 1);
    let over = [live("r1", 1, false)];
    assert_eq!(
        texts(&cycle(&mut tracker, &source, &over, false).await),
        ["Read src/2.rs"]
    );
    let reads = source.reads_of("r1");
    cycle(&mut tracker, &source, &over, false).await;
    assert_eq!(source.reads_of("r1"), reads, "not read again");
    // Its lines stay at the station.
    assert_eq!(tracker.last_lines("developer", "r1", 3).len(), 2);
    // A run that was over before the tracker saw it is never read.
    cycle(&mut tracker, &source, &[live("r9", 0, false)], false).await;
    assert_eq!(source.reads_of("r9"), 0);
}

#[tokio::test]
async fn a_cycle_reads_at_most_20_runs_the_oldest_first_and_the_rest_come_next() {
    let (source, mut tracker) = (script(), Tracker::default());
    let ids: Vec<String> = (0..25).map(|n| format!("r{n:02}")).collect();
    let mut runs = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        source
            .work_dirs
            .lock()
            .unwrap()
            .insert(id.clone(), "/w/r/x".to_owned());
        runs.push(live(id, i64::try_from(n).unwrap(), true));
    }
    runs.reverse();
    cycle(&mut tracker, &source, &runs, false).await;
    let first: Vec<&String> = ids.iter().filter(|id| source.reads_of(id) > 0).collect();
    assert_eq!(first, ids[..20].iter().collect::<Vec<_>>());
    cycle(&mut tracker, &source, &runs, false).await;
    assert!(ids[20..].iter().all(|id| source.reads_of(id) == 1));
}

#[tokio::test]
async fn seventy_new_lines_announce_fifty_and_the_station_keeps_fifty() {
    let (source, mut tracker) = (script(), Tracker::default());
    let runs = [live("r1", 1, true)];
    cycle(&mut tracker, &source, &runs, true).await;
    source.say("r1", 70);
    let emitted = cycle(&mut tracker, &source, &runs, false).await;
    assert_eq!(emitted.len(), 50);
    assert_eq!(emitted[0].line.seq, 21);
    assert_eq!(emitted[49].line.seq, 70);
    assert_eq!(tracker.last_lines("developer", "r1", 100).len(), 50);
}

#[tokio::test]
async fn a_failed_read_is_retried_without_losing_lines_and_given_up_after_three_cycles() {
    let (source, mut tracker) = (script(), Tracker::default());
    source.say("r1", 1);
    let runs = [live("r1", 1, true)];
    source.failing.lock().unwrap().insert("r1".to_owned());
    assert!(cycle(&mut tracker, &source, &runs, false).await.is_empty());
    source.failing.lock().unwrap().clear();
    assert_eq!(
        texts(&cycle(&mut tracker, &source, &runs, false).await),
        ["Read src/1.rs"]
    );
    // Three failed cycles in a row, then never again, even when Multica recovers.
    source.failing.lock().unwrap().insert("r1".to_owned());
    for _ in 0..3 {
        cycle(&mut tracker, &source, &runs, false).await;
    }
    let reads = source.reads_of("r1");
    source.failing.lock().unwrap().clear();
    source.say("r1", 1);
    assert!(cycle(&mut tracker, &source, &runs, false).await.is_empty());
    assert_eq!(source.reads_of("r1"), reads);
    assert_eq!(
        tracker.last_lines("developer", "r1", 3).len(),
        1,
        "lines so far stay"
    );
}

#[tokio::test]
async fn failing_runs_do_not_keep_a_newer_run_waiting() {
    let (source, mut tracker) = (script(), Tracker::default());
    let mut runs = Vec::new();
    for n in 0..20 {
        let id = format!("bad{n:02}");
        source
            .work_dirs
            .lock()
            .unwrap()
            .insert(id.clone(), "/w/r/x".to_owned());
        source.failing.lock().unwrap().insert(id.clone());
        runs.push(live(&id, n, true));
    }
    cycle(&mut tracker, &source, &runs, false).await;
    source
        .work_dirs
        .lock()
        .unwrap()
        .insert("new".to_owned(), "/w/r/x".to_owned());
    source.say("new", 1);
    runs.push(live("new", 100, true));
    let first = cycle(&mut tracker, &source, &runs, false).await;
    let second = cycle(&mut tracker, &source, &runs, false).await;
    assert_eq!(
        first.len() + second.len(),
        1,
        "the newer run was read within two cycles"
    );
    // Each failing run is given up after 3 failed cycles.
    cycle(&mut tracker, &source, &runs, false).await;
    let reads: usize = (0..20)
        .map(|n| source.reads_of(&format!("bad{n:02}")))
        .sum();
    cycle(&mut tracker, &source, &runs, false).await;
    cycle(&mut tracker, &source, &runs, false).await;
    assert_eq!(
        (0..20)
            .map(|n| source.reads_of(&format!("bad{n:02}")))
            .sum::<usize>(),
        reads
    );
    assert_eq!(reads, 60);
}

#[tokio::test]
async fn a_run_multica_does_not_show_is_given_up_at_once_and_a_run_that_leaves_is_dropped() {
    let (source, mut tracker) = (script(), Tracker::default());
    source.say("r1", 1);
    source.gone.lock().unwrap().insert("r1".to_owned());
    let runs = [live("r1", 1, true)];
    cycle(&mut tracker, &source, &runs, false).await;
    cycle(&mut tracker, &source, &runs, false).await;
    assert_eq!(source.reads_of("r1"), 1);
    // Leaving the snapshot drops the run; coming back starts it again from the first message.
    source
        .work_dirs
        .lock()
        .unwrap()
        .insert("r4".to_owned(), "/w/r/x".to_owned());
    source.say("r4", 2);
    cycle(&mut tracker, &source, &[live("r4", 1, true)], true).await;
    cycle(&mut tracker, &source, &[], false).await;
    let emitted = cycle(&mut tracker, &source, &[live("r4", 1, true)], false).await;
    assert_eq!(emitted.len(), 2);
}
