//! `run_case`: one role's turn in a materialized workspace, collected into a redacted record.

use crate::evals::domain::{Case, Effects, Inputs, RunRecord, Turn, redact};

/// A materialized case: the handle of the workspace and the inputs it was made from.
#[derive(Debug)]
pub struct Prepared<H> {
    /// The workspace.
    pub handle: H,
    /// What the run is made from; the use case adds the rubric version.
    pub inputs: Inputs,
}

/// Builds the world a case describes and observes it afterwards.
pub trait CaseWorkspace {
    /// A materialized workspace.
    type Handle;

    /// Builds the fixture repository, the stand-in state and the run directory.
    ///
    /// # Errors
    /// A one-line reason when the workspace cannot be built.
    fn materialize(&self, case: &Case) -> Result<Prepared<Self::Handle>, String>;

    /// Reads the effects of the turn from the workspace.
    ///
    /// # Errors
    /// A one-line reason when they cannot be read.
    fn collect(&self, handle: &Self::Handle, case: &Case) -> Result<Effects, String>;

    /// Removes the workspace.
    fn discard(&self, handle: Self::Handle);

    /// Keeps the workspace and returns where it is.
    fn keep(&self, handle: Self::Handle) -> String;
}

/// Plays one role's turn in a workspace.
pub trait AgentRunner<H> {
    /// What the record says ran the turn: `scripted`, or the provider runner.
    fn kind(&self) -> String;

    /// Runs the turn, bounded by the case's limits.
    fn run(&self, handle: &H, case: &Case) -> Turn;
}

/// Stores a finished record.
pub trait RecordSink {
    /// Stores the record.
    ///
    /// # Errors
    /// A one-line reason when it cannot be written.
    fn store(&self, record: &RunRecord) -> Result<(), String>;
}

/// What a run needs besides its ports.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Version of the rubric the record will be graded with.
    pub rubric_version: u32,
    /// A name for the set of runs.
    pub label: Option<String>,
    /// Texts replaced by `[redacted]` in the record.
    pub secrets: Vec<String>,
    /// Keep the workspace instead of removing it.
    pub keep: bool,
}

/// A finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// The stored record.
    pub record: RunRecord,
    /// Where the workspace was kept, when it was.
    pub kept: Option<String>,
}

/// Materializes the case, runs the agent, collects the effects, redacts and stores the record,
/// and removes the workspace unless it is kept. The workspace is removed on every path.
///
/// # Errors
/// A one-line reason when the workspace cannot be built or the record cannot be stored. A failure
/// to read the effects is not an error: it goes in `effects.collect_error` and the record fails
/// its grade.
pub fn run_case<W, R>(
    workspace: &W,
    runner: &R,
    sink: &dyn RecordSink,
    case: &Case,
    options: &RunOptions,
) -> Result<RunOutcome, String>
where
    W: CaseWorkspace,
    R: AgentRunner<W::Handle>,
{
    let Prepared { handle, mut inputs } = workspace.materialize(case)?;
    inputs.rubric_version = options.rubric_version;
    inputs.runner = runner.kind();
    let turn = runner.run(&handle, case);
    let effects = workspace
        .collect(&handle, case)
        .unwrap_or_else(|reason| unreadable(case, reason));
    let mut record = RunRecord {
        version: 1,
        case: case.id.clone(),
        label: options.label.clone(),
        inputs,
        turns: vec![turn],
        effects,
        judgments: Vec::new(),
    };
    redact(&mut record, &options.secrets);
    let stored = sink.store(&record);
    let kept = if options.keep {
        Some(workspace.keep(handle))
    } else {
        workspace.discard(handle);
        None
    };
    stored?;
    Ok(RunOutcome { record, kept })
}

fn unreadable(case: &Case, reason: String) -> Effects {
    Effects {
        status_changes: Vec::new(),
        final_status: case.issue.status.clone(),
        assignee: None,
        comments: Vec::new(),
        metadata: case.issue.metadata.clone(),
        created_issues: Vec::new(),
        prs: Vec::new(),
        branches: std::collections::BTreeMap::new(),
        unsupported_calls: Vec::new(),
        collect_error: Some(reason),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;
    use crate::evals::domain::{Budget, Expectation, IssueSpec, Limits};

    #[derive(Default)]
    struct Fake {
        events: RefCell<Vec<String>>,
        fail_materialize: bool,
        fail_collect: bool,
        fail_store: bool,
        stored: RefCell<Vec<RunRecord>>,
    }

    impl CaseWorkspace for Fake {
        type Handle = u8;
        fn materialize(&self, _: &Case) -> Result<Prepared<u8>, String> {
            self.events.borrow_mut().push("materialize".into());
            if self.fail_materialize {
                return Err("no git".into());
            }
            Ok(Prepared {
                handle: 7,
                inputs: Inputs {
                    case_blob: "b".into(),
                    fixture_tree: "t".into(),
                    brief_version: 1,
                    rubric_version: 0,
                    roles: BTreeMap::new(),
                    workflow: "w".into(),
                    runner: "scripted".into(),
                    provider: None,
                    provider_version: None,
                    model: None,
                    image: None,
                },
            })
        }
        fn collect(&self, handle: &u8, case: &Case) -> Result<Effects, String> {
            self.events.borrow_mut().push(format!("collect {handle}"));
            if self.fail_collect {
                return Err("git failed".into());
            }
            let mut effects = unreadable(case, String::new());
            effects.collect_error = None;
            effects.final_status = "done".into();
            effects.comments = vec![crate::evals::domain::CommentEffect {
                author: case.role.clone(),
                parent: None,
                body: "the secret is hunter2".into(),
            }];
            Ok(effects)
        }
        fn discard(&self, _: u8) {
            self.events.borrow_mut().push("discard".into());
        }
        fn keep(&self, _: u8) -> String {
            self.events.borrow_mut().push("keep".into());
            "/kept".into()
        }
    }

    impl AgentRunner<u8> for Fake {
        fn kind(&self) -> String {
            "scripted".into()
        }
        fn run(&self, handle: &u8, case: &Case) -> Turn {
            self.events.borrow_mut().push(format!("run {handle}"));
            Turn {
                role: case.role.clone(),
                outcome: "exited".into(),
                exit_code: Some(0),
                duration_ms: 3,
                num_turns: None,
                usage: vec![],
                tool_calls: vec![],
                tool_calls_omitted: 0,
                reason: None,
            }
        }
    }

    impl RecordSink for Fake {
        fn store(&self, record: &RunRecord) -> Result<(), String> {
            self.events.borrow_mut().push("store".into());
            if self.fail_store {
                return Err("disk full".into());
            }
            self.stored.borrow_mut().push(record.clone());
            Ok(())
        }
    }

    fn case() -> Case {
        Case {
            version: 1,
            id: "c".into(),
            description: "d".into(),
            role: "ciso".into(),
            fixture: "f".into(),
            repository: "r".into(),
            branch: None,
            issue: IssueSpec {
                key: "EVAL-1".into(),
                title: "t".into(),
                description_file: "d.md".into(),
                status: "design_review".into(),
                metadata: BTreeMap::new(),
                comments: vec![],
                parent: None,
                creator: None,
            },
            prs: vec![],
            checks: vec![],
            model: None,
            limits: Limits::default(),
            budget: Budget::default(),
            expect: Expectation::default(),
        }
    }

    fn run(fake: &Fake, options: &RunOptions) -> Result<RunOutcome, String> {
        run_case(fake, fake, fake, &case(), options)
    }

    #[test]
    fn a_run_materializes_runs_collects_stores_and_discards_in_order() {
        let fake = Fake::default();
        let options = RunOptions {
            rubric_version: 4,
            label: Some("baseline".into()),
            ..RunOptions::default()
        };
        let outcome = run(&fake, &options).unwrap();
        assert_eq!(
            *fake.events.borrow(),
            ["materialize", "run 7", "collect 7", "store", "discard"]
        );
        assert_eq!(outcome.kept, None);
        assert_eq!(outcome.record.inputs.rubric_version, 4);
        assert_eq!(outcome.record.inputs.runner, "scripted");
        assert_eq!(outcome.record.label.as_deref(), Some("baseline"));
        assert_eq!(outcome.record.turns[0].duration_ms, 3);
        assert_eq!(fake.stored.borrow()[0], outcome.record);
    }

    #[test]
    fn the_record_is_redacted_before_it_is_stored() {
        let fake = Fake::default();
        let options = RunOptions {
            secrets: vec!["hunter2".into()],
            ..RunOptions::default()
        };
        let outcome = run(&fake, &options).unwrap();
        let body = &fake.stored.borrow()[0].effects.comments[0].body;
        assert_eq!(body, "the secret is [redacted]");
        assert_eq!(&outcome.record.effects.comments[0].body, body);
    }

    #[test]
    fn keep_returns_where_the_workspace_is_and_does_not_discard_it() {
        let fake = Fake::default();
        let options = RunOptions {
            keep: true,
            ..RunOptions::default()
        };
        let outcome = run(&fake, &options).unwrap();
        assert_eq!(outcome.kept.as_deref(), Some("/kept"));
        assert_eq!(
            fake.events.borrow().last().map(String::as_str),
            Some("keep")
        );
    }

    #[test]
    fn a_collect_failure_goes_in_the_record_and_the_workspace_is_still_removed() {
        let fake = Fake {
            fail_collect: true,
            ..Fake::default()
        };
        let outcome = run(&fake, &RunOptions::default()).unwrap();
        assert_eq!(
            outcome.record.effects.collect_error.as_deref(),
            Some("git failed")
        );
        assert_eq!(outcome.record.effects.final_status, "design_review");
        assert_eq!(
            fake.events.borrow().last().map(String::as_str),
            Some("discard")
        );
    }

    #[test]
    fn a_store_failure_is_an_error_but_the_workspace_is_removed() {
        let fake = Fake {
            fail_store: true,
            ..Fake::default()
        };
        assert_eq!(run(&fake, &RunOptions::default()).unwrap_err(), "disk full");
        assert_eq!(
            fake.events.borrow().last().map(String::as_str),
            Some("discard")
        );
    }

    #[test]
    fn a_materialize_failure_runs_nothing() {
        let fake = Fake {
            fail_materialize: true,
            ..Fake::default()
        };
        assert_eq!(run(&fake, &RunOptions::default()).unwrap_err(), "no git");
        assert_eq!(*fake.events.borrow(), ["materialize"]);
    }
}
