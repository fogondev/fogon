//! The files `fogon init project` and "open a folder" create in a repository, embedded at build
//! time. One place for the CLI and `fogond`.

use fogon_core::factory::application::ProjectTemplates;

/// `.github/workflows/security.yml` and the lines of `.gitignore`.
pub const PROJECT_TEMPLATES: ProjectTemplates<'static> = ProjectTemplates {
    security_workflow: include_str!("../../../templates/ci/security.yml"),
    gitignore: include_str!("../../../templates/project/gitignore"),
};

#[cfg(test)]
mod tests {
    use super::PROJECT_TEMPLATES;

    #[test]
    fn the_templates_are_not_empty() {
        assert!(PROJECT_TEMPLATES.security_workflow.contains("name:"));
        assert!(PROJECT_TEMPLATES.gitignore.contains(".env"));
    }
}
