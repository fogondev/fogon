use super::reviews_only::{ChangedFile, Comparison, reviews_only};

fn file(name: &str, from: Option<&str>) -> ChangedFile {
    ChangedFile {
        filename: name.into(),
        previous_filename: from.map(Into::into),
    }
}

fn cmp(status: &str, files: Option<Vec<ChangedFile>>) -> Comparison {
    Comparison {
        status: status.into(),
        files,
    }
}

#[test]
fn reports_under_the_prefix_stand_for_the_approved_head() {
    let files = vec![
        file(".fogon/reviews/FOGO-1-security.md", None),
        file(".fogon/reviews/FOGO-2-design.md", None),
        file(".fogon/reviews/b.md", Some(".fogon/reviews/a.md")),
    ];
    assert!(reviews_only(&cmp("ahead", Some(files))));
    assert!(reviews_only(&cmp("ahead", Some(Vec::new()))));
}

#[test]
fn anything_else_is_a_mismatch() {
    let report = file(".fogon/reviews/a.md", None);
    let code = file("src/lib.rs", None);
    let from_outside = file(".fogon/reviews/a.md", Some("src/a.rs"));
    assert!(!reviews_only(&cmp(
        "ahead",
        Some(vec![report.clone(), code])
    )));
    assert!(!reviews_only(&cmp("ahead", Some(vec![from_outside]))));
    for status in ["diverged", "behind", "identical", ""] {
        assert!(!reviews_only(&cmp(status, Some(vec![report.clone()]))));
    }
    assert!(!reviews_only(&cmp("ahead", None)));
    assert!(!reviews_only(&cmp("ahead", Some(vec![report; 300]))));
}

#[test]
fn look_alike_paths_do_not_match() {
    for path in [
        ".fogon/Reviews/a.md",
        ".fogon/reviewsx.md",
        "x/.fogon/reviews/a.md",
        ".fogon/reviews",
    ] {
        assert!(
            !reviews_only(&cmp("ahead", Some(vec![file(path, None)]))),
            "{path}"
        );
    }
}
