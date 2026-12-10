//! The line tracker (FOGO-92 "The line tracker"): which runs the collector reads, in what order,
//! and the last action lines of each station. It is a state machine over plain values: `plan` says
//! what to read, [`fetch`] reads it (no lock is held while it does), and `apply` stores the result.

use std::collections::{HashMap, HashSet, VecDeque};

use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::line::application::{LineError, RunMessageSource};
use fogon_core::line::domain::{Line, summarize};

/// The most runs read in one cycle.
const READS_PER_CYCLE: usize = 20;
/// The most lines a station keeps.
const STATION_LINES: usize = 50;
/// The most events one run gives in one cycle (older lines are stored only).
const EVENTS_PER_RUN: usize = 50;
/// A run whose reads fail this many cycles in a row is given up.
const MAX_FAILURES: u32 = 3;
/// The most given-up run IDs remembered.
const GIVEN_UP: usize = 500;

/// A run of a factory agent as the last snapshot shows it.
#[derive(Debug, Clone)]
pub(crate) struct Live {
    pub(crate) run: String,
    pub(crate) issue: RemoteId,
    /// The issue's key (`FOGO-12`), for the approval cards.
    pub(crate) issue_key: String,
    pub(crate) agent: String,
    pub(crate) created_at: Timestamp,
    pub(crate) in_flight: bool,
}

struct Tracked {
    run: String,
    issue: RemoteId,
    agent: String,
    after: u64,
    work_dir: Option<String>,
    failures: u32,
}

/// What to read for one run.
pub(crate) struct Job {
    run: String,
    issue: RemoteId,
    after: u64,
    work_dir: Option<String>,
    /// The run is over: this is its last read.
    last: bool,
}

/// What reading one run gave.
pub(crate) enum Read {
    /// Not read: the run has no work directory yet and is not over.
    Waiting,
    Failed(LineError),
    Done {
        work_dir: Option<String>,
        last_seq: Option<u64>,
        lines: Vec<Line>,
    },
}

/// A new line to announce.
pub(crate) struct Emitted {
    pub(crate) agent: String,
    pub(crate) run: String,
    pub(crate) line: Line,
}

#[derive(Default)]
pub(crate) struct Tracker {
    /// Tracked runs in reading order.
    queue: Vec<Tracked>,
    given_up: VecDeque<String>,
    /// Per agent: its last lines with their run.
    stations: HashMap<String, VecDeque<(String, Line)>>,
    /// Per agent: the latest run the tracker read.
    latest: HashMap<String, String>,
}

impl Tracker {
    /// Drops the runs that left `live`, starts tracking the new in-flight ones (oldest first) and
    /// returns what to read this cycle.
    pub(crate) fn plan(&mut self, live: &[Live]) -> Vec<Job> {
        let by_run: HashMap<&str, &Live> = live.iter().map(|l| (l.run.as_str(), l)).collect();
        self.queue.retain(|t| by_run.contains_key(t.run.as_str()));
        let known: HashSet<&str> = self.queue.iter().map(|t| t.run.as_str()).collect();
        let mut fresh: Vec<&Live> = live
            .iter()
            .filter(|l| l.in_flight && !known.contains(l.run.as_str()) && !self.is_given_up(&l.run))
            .collect();
        fresh.sort_by(|a, b| (a.created_at, &a.run).cmp(&(b.created_at, &b.run)));
        self.queue.extend(fresh.into_iter().map(|l| Tracked {
            run: l.run.clone(),
            issue: l.issue.clone(),
            agent: l.agent.clone(),
            after: 0,
            work_dir: None,
            failures: 0,
        }));
        self.queue
            .iter()
            .take(READS_PER_CYCLE)
            .map(|t| Job {
                run: t.run.clone(),
                issue: t.issue.clone(),
                after: t.after,
                work_dir: t.work_dir.clone(),
                last: by_run.get(t.run.as_str()).is_some_and(|l| !l.in_flight),
            })
            .collect()
    }

    fn is_given_up(&self, run: &str) -> bool {
        self.given_up.iter().any(|id| id == run)
    }

    fn give_up(&mut self, run: &str) {
        self.queue.retain(|t| t.run != run);
        if !self.is_given_up(run) {
            if self.given_up.len() == GIVEN_UP {
                self.given_up.pop_front();
            }
            self.given_up.push_back(run.to_owned());
        }
    }

    /// Stores what the reads gave, in the order of `jobs`, and returns the lines to announce
    /// (none when `baseline`). Runs that were read go to the back of the queue, the failed ones
    /// last, so a run that always fails cannot keep newer ones waiting.
    pub(crate) fn apply(&mut self, reads: Vec<(Job, Read)>, baseline: bool) -> Vec<Emitted> {
        let mut emitted = Vec::new();
        let (mut waiting, mut read_ok, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for (job, read) in reads {
            let Some(at) = self.queue.iter().position(|t| t.run == job.run) else {
                continue;
            };
            match read {
                Read::Waiting => waiting.push(self.queue.remove(at)),
                Read::Failed(LineError::NotFound) => self.give_up(&job.run),
                Read::Failed(LineError::Failed) => {
                    let mut tracked = self.queue.remove(at);
                    tracked.failures += 1;
                    if tracked.failures >= MAX_FAILURES {
                        self.give_up(&tracked.run);
                    } else {
                        failed.push(tracked);
                    }
                }
                Read::Done {
                    work_dir,
                    last_seq,
                    lines,
                } => {
                    let mut tracked = self.queue.remove(at);
                    tracked.failures = 0;
                    tracked.work_dir = work_dir;
                    tracked.after = last_seq.unwrap_or(tracked.after);
                    self.latest
                        .insert(tracked.agent.clone(), tracked.run.clone());
                    let station = self.stations.entry(tracked.agent.clone()).or_default();
                    for line in &lines {
                        if station.len() == STATION_LINES {
                            station.pop_front();
                        }
                        station.push_back((tracked.run.clone(), line.clone()));
                    }
                    if !baseline {
                        let skip = lines.len().saturating_sub(EVENTS_PER_RUN);
                        emitted.extend(lines.into_iter().skip(skip).map(|line| Emitted {
                            agent: tracked.agent.clone(),
                            run: tracked.run.clone(),
                            line,
                        }));
                    }
                    if !job.last {
                        read_ok.push(tracked);
                    }
                }
            }
        }
        self.queue.extend(read_ok);
        self.queue.extend(waiting);
        self.queue.extend(failed);
        emitted
    }

    /// The last `count` lines of `run` at `agent`'s station, newest last.
    pub(crate) fn last_lines(&self, agent: &str, run: &str, count: usize) -> Vec<Line> {
        let mut lines: Vec<Line> = self
            .stations
            .get(agent)
            .into_iter()
            .flatten()
            .rev()
            .filter(|(id, _)| id == run)
            .take(count)
            .map(|(_, line)| line.clone())
            .collect();
        lines.reverse();
        lines
    }

    /// The work directory of each tracked run that has one.
    pub(crate) fn work_dirs(&self) -> HashMap<String, String> {
        self.queue
            .iter()
            .filter_map(|t| Some((t.run.clone(), t.work_dir.clone()?)))
            .collect()
    }

    /// The latest run the tracker read for `agent`.
    pub(crate) fn latest_run(&self, agent: &str) -> Option<&str> {
        self.latest.get(agent).map(String::as_str)
    }
}

/// Reads one job: the run's work directory when it is not known yet, then its new messages. Holds
/// no lock; the caller applies the result.
pub(crate) async fn fetch(source: &dyn RunMessageSource, job: &Job) -> Read {
    let Ok(run) = RemoteId::new(job.run.as_str()) else {
        return Read::Failed(LineError::Failed);
    };
    let work_dir = match &job.work_dir {
        Some(dir) => Some(dir.clone()),
        None => match source.run_work_dir(&job.issue, &run).await {
            Ok(dir) => dir,
            Err(error) => return Read::Failed(error),
        },
    };
    if work_dir.is_none() && !job.last {
        return Read::Waiting;
    }
    match source.run_messages(&run, job.after).await {
        Ok(messages) => Read::Done {
            last_seq: messages.last().map(|m| m.seq),
            lines: messages
                .iter()
                .filter_map(|m| summarize(m, work_dir.as_deref()))
                .collect(),
            work_dir,
        },
        Err(error) => Read::Failed(error),
    }
}

#[cfg(test)]
#[path = "line_tests.rs"]
mod tests;
