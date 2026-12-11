use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::line::application::{LineError, RunMessageSource};
use fogon_core::line::domain::RunMessage;

use super::{Live, Tracker, fetch};

/// A source that follows a script: work directories per run, runs that fail, runs Multica does
/// not show.
#[derive(Default)]
struct Script {
    failing: Mutex<HashSet<String>>,
    gone: Mutex<HashSet<String>>,
    work_dirs: Mutex<HashMap<String, String>>,
    reads: Mutex<Vec<String>>,
}

impl Script {
    fn set_dir(&self, run: &str) {
        self.work_dirs
            .lock()
            .unwrap()
            .insert(run.to_owned(), "/w/r/x".to_owned());
    }

    fn reads_of(&self, run: &str) -> usize {
        self.reads
            .lock()
            .unwrap()
            .iter()
            .filter(|id| *id == run)
            .count()
    }
}

#[async_trait]
impl RunMessageSource for Script {
    async fn run_messages(&self, _: &RemoteId, _: u64) -> Result<Vec<RunMessage>, LineError> {
        Ok(Vec::new())
    }

    async fn run_work_dir(
        &self,
        _: &RemoteId,
        run: &RemoteId,
    ) -> Result<Option<String>, LineError> {
        self.reads.lock().unwrap().push(run.to_string());
        if self.gone.lock().unwrap().contains(run.as_str()) {
            return Err(LineError::NotFound);
        }
        if self.failing.lock().unwrap().contains(run.as_str()) {
            return Err(LineError::Failed);
        }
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

async fn cycle(tracker: &mut Tracker, source: &Script, runs: &[Live]) {
    let mut reads = Vec::new();
    for job in tracker.plan(runs) {
        let read = fetch(source, &job).await;
        reads.push((job, read));
    }
    tracker.apply(reads);
}

#[tokio::test]
async fn a_run_waits_for_its_work_directory_unless_it_is_over() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    let runs = [live("r2", 1, true)];
    cycle(&mut tracker, &source, &runs).await;
    assert!(tracker.work_dirs().is_empty(), "no work directory yet");
    source.set_dir("r2");
    cycle(&mut tracker, &source, &runs).await;
    assert_eq!(tracker.work_dirs()["r2"], "/w/r/x");
    // The work directory is kept: the run is not asked again while it is in flight.
    let asked = source.reads_of("r2");
    cycle(&mut tracker, &source, &runs).await;
    assert_eq!(source.reads_of("r2"), asked);
    // A run that ends without one is asked once more, then no longer tracked.
    let ends = [live("r3", 2, true)];
    cycle(&mut tracker, &source, &ends).await;
    let ended = [live("r3", 2, false)];
    cycle(&mut tracker, &source, &ended).await;
    let last = source.reads_of("r3");
    cycle(&mut tracker, &source, &ended).await;
    assert_eq!(source.reads_of("r3"), last, "not asked again");
}

#[tokio::test]
async fn a_finished_run_gets_one_last_read_and_a_run_over_before_it_was_seen_is_never_read() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    source.set_dir("r1");
    cycle(&mut tracker, &source, &[live("r1", 1, true)]).await;
    let over = [live("r1", 1, false)];
    cycle(&mut tracker, &source, &over).await;
    assert!(tracker.work_dirs().is_empty(), "no longer tracked");
    cycle(&mut tracker, &source, &[live("r9", 0, false)]).await;
    assert_eq!(source.reads_of("r9"), 0);
}

#[tokio::test]
async fn a_cycle_reads_at_most_20_runs_the_oldest_first_and_the_rest_come_next() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    let ids: Vec<String> = (0..25).map(|n| format!("r{n:02}")).collect();
    let mut runs = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        runs.push(live(id, i64::try_from(n).unwrap(), true));
    }
    runs.reverse();
    cycle(&mut tracker, &source, &runs).await;
    let first: Vec<&String> = ids.iter().filter(|id| source.reads_of(id) > 0).collect();
    assert_eq!(first, ids[..20].iter().collect::<Vec<_>>());
    cycle(&mut tracker, &source, &runs).await;
    assert!(ids[20..].iter().all(|id| source.reads_of(id) == 1));
}

#[tokio::test]
async fn a_failing_run_is_retried_and_given_up_after_three_cycles() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    source.set_dir("r1");
    let runs = [live("r1", 1, true)];
    source.failing.lock().unwrap().insert("r1".to_owned());
    cycle(&mut tracker, &source, &runs).await;
    source.failing.lock().unwrap().clear();
    cycle(&mut tracker, &source, &runs).await;
    assert_eq!(
        tracker.work_dirs()["r1"],
        "/w/r/x",
        "recovered after one failure"
    );
    // Three failed cycles in a row, then never again, even when Multica recovers.
    let (source, mut tracker) = (Script::default(), Tracker::default());
    source.failing.lock().unwrap().insert("r1".to_owned());
    for _ in 0..3 {
        cycle(&mut tracker, &source, &runs).await;
    }
    let reads = source.reads_of("r1");
    source.failing.lock().unwrap().clear();
    source.set_dir("r1");
    cycle(&mut tracker, &source, &runs).await;
    assert_eq!(source.reads_of("r1"), reads);
    assert!(tracker.work_dirs().is_empty());
}

#[tokio::test]
async fn failing_runs_do_not_keep_a_newer_run_waiting() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    let mut runs = Vec::new();
    for n in 0..20 {
        let id = format!("bad{n:02}");
        source.failing.lock().unwrap().insert(id.clone());
        runs.push(live(&id, n, true));
    }
    cycle(&mut tracker, &source, &runs).await;
    source.set_dir("new");
    runs.push(live("new", 100, true));
    cycle(&mut tracker, &source, &runs).await;
    cycle(&mut tracker, &source, &runs).await;
    assert!(
        tracker.work_dirs().contains_key("new"),
        "the newer run was read within two cycles"
    );
}

#[tokio::test]
async fn a_run_multica_does_not_show_is_given_up_at_once_and_a_run_that_leaves_is_dropped() {
    let (source, mut tracker) = (Script::default(), Tracker::default());
    source.gone.lock().unwrap().insert("r1".to_owned());
    let runs = [live("r1", 1, true)];
    cycle(&mut tracker, &source, &runs).await;
    cycle(&mut tracker, &source, &runs).await;
    assert_eq!(source.reads_of("r1"), 1);
    // Leaving the snapshot drops the run; coming back starts it again.
    source.set_dir("r4");
    cycle(&mut tracker, &source, &[live("r4", 1, true)]).await;
    cycle(&mut tracker, &source, &[]).await;
    assert!(tracker.work_dirs().is_empty());
    cycle(&mut tracker, &source, &[live("r4", 1, true)]).await;
    assert_eq!(tracker.work_dirs()["r4"], "/w/r/x");
}
