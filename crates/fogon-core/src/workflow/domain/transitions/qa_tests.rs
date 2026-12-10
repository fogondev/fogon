//! M7 on the v1 brigade (D91): QA is the gate before `ready_for_human`.

use std::collections::BTreeMap;

use super::*;
use crate::factory::domain::Timestamp;
use crate::workflow::domain::MessageKind;

fn table() -> Table {
    let json = r#"{"limit":3,
      "agents":{"chief-of-staff":"a-chief","developer":"a-dev","qa":"a-qa","ci-gate":"a-gate"},
      "projects":{"p1":{"steps":[
        {"status":"backlog"},
        {"status":"todo","handler":"chief-of-staff","next":"in_dev"},
        {"status":"in_dev","handler":"developer","next":"integration"},
        {"status":"integration","handler":"ci-gate","next":"qa_review","back":"in_dev"},
        {"status":"qa_review","handler":"qa","next":"ready_for_human","back":"in_dev"},
        {"status":"ready_for_human","handler":"chief-of-staff","back":"integration"},
        {"status":"blocked"},{"status":"done"},{"status":"cancelled"}]}}}"#;
    let policy: WorkflowPolicy = serde_json::from_str(json).unwrap();
    policy.table("p1").unwrap()
}

const HEAD_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HEAD_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn verdict(agent: &str, at: i64, gate: &str, result: &str, head: Option<&str>) -> Message {
    Message {
        author_id: agent.into(),
        at: Timestamp(at),
        kind: MessageKind::Verdict,
        gate: Some(gate.into()),
        result: Some(result.into()),
        transition: Some((gate.into(), "ready_for_human".into())),
        head: head.map(str::to_owned),
    }
}

fn facts(status: &str, messages: Vec<Message>) -> Facts {
    Facts {
        key: "FOGO-1".into(),
        status: status.into(),
        entered: Timestamp(100),
        blocked_from: None,
        kind: None,
        blocked_visit: None,
        resets: BTreeMap::new(),
        rejects: BTreeMap::new(),
        messages,
        edited: Vec::new(),
        unreadable: Vec::new(),
    }
}

fn integrated(head: &str) -> Message {
    let mut gate = verdict("a-gate", 90, "integration", "approved", Some(head));
    gate.transition = Some(("integration".into(), "qa_review".into()));
    gate
}

#[test]
fn qa_is_a_gate_and_ready_for_human_goes_back_to_integration() {
    let t = table();
    assert!(t.is_gate("qa_review"));
    assert_eq!(t.back("qa_review", None), Some("in_dev"));
    assert_eq!(t.back("ready_for_human", None), Some("integration"));
}

#[test]
fn ready_for_human_needs_the_qa_approval_of_the_integrated_head() {
    let t = table();
    let go = |messages| check_move(&t, "qa", &facts("qa_review", messages), "ready_for_human");
    let approval = |head| verdict("a-qa", 150, "qa_review", "approved", head);
    let gate = integrated(HEAD_A);
    assert_eq!(go(vec![gate.clone(), approval(Some(HEAD_A))]), Ok(()));
    let wrong = go(vec![gate.clone(), approval(Some(HEAD_B))]).unwrap_err();
    assert!(wrong.0.contains("not the integrated head"), "{wrong:?}");
    assert!(go(vec![gate.clone(), approval(None)]).is_err());
    assert!(
        go(vec![approval(Some(HEAD_A))]).is_err(),
        "no integrated head"
    );
}

#[test]
fn nobody_skips_the_qa_gate() {
    let t = table();
    let developer = facts("in_dev", vec![]);
    assert!(check_move(&t, "developer", &developer, "ready_for_human").is_err());
    let integration = facts("integration", vec![integrated(HEAD_A)]);
    assert!(check_move(&t, "ci-gate", &integration, "ready_for_human").is_err());
}

#[test]
fn a_chief_of_staff_return_from_blocked_to_ready_for_human_checks_the_qa_head() {
    let t = table();
    let mut blocked = facts(
        "blocked",
        vec![
            integrated(HEAD_A),
            verdict("a-qa", 150, "qa_review", "approved", Some(HEAD_B)),
        ],
    );
    blocked.blocked_from = Some("ready_for_human".into());
    blocked.blocked_visit = Some((Timestamp(100), Timestamp(200)));
    let wrong = check_move(&t, "chief-of-staff", &blocked, "ready_for_human").unwrap_err();
    assert!(wrong.0.contains("not the integrated head"), "{wrong:?}");
}
